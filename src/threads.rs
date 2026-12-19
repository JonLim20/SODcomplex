//! Background threads in the browser.
//!
//! The browser version is built twice (see docs/BUILDING.md, "Web version"):
//!
//! - **threaded** (`target_feature = "atomics"`): Web Workers share the program's memory. A
//!   rayon pool of one worker per CPU core (`pool()`) does the parallel work, and a few
//!   long-lived threads (`spawn`) run the background jobs, so the page never waits for them;
//! - **single-threaded**: for browsers that can't share memory between workers. Jobs run on the
//!   page's own thread, as before.
//!
//! Rules on the page's main thread in the threaded build (the browser forbids it to block, and
//! a blocked wait there stops the program):
//!
//! - main-thread `par_iter`s run on the main thread alone (rayon's fallback pool for "no
//!   threads"), never on `pool()`;
//! - locks shared with the workers are taken with `PLock::plock`, which spins instead of
//!   waiting;
//! - the main thread hands work over with `Signal` (atomic wait/notify), which never blocks it.
//!
//! On the desktop none of this is used: threads are ordinary `std::thread`s.

use std::sync::{Mutex, MutexGuard};

/// `Mutex::lock` that never makes the browser's main thread wait (it spins there instead), and
/// shrugs off poisoning. On the desktop it is an ordinary `lock`.
pub trait PLock<T> {
    fn plock(&self) -> MutexGuard<'_, T>;
}

impl<T> PLock<T> for Mutex<T> {
    #[inline]
    fn plock(&self) -> MutexGuard<'_, T> {
        #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
        loop {
            match self.try_lock() {
                Ok(g) => return g,
                Err(std::sync::TryLockError::Poisoned(p)) => return p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => std::hint::spin_loop(),
            }
        }
        #[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
        self.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Run `f` and wait for it, using every core. For the heavy steps the page does while it
/// waits anyway (terrain details, raised layers, the 3D scene): in the threaded browser build
/// they run on the worker pool while the main thread spins, instead of on the main thread
/// alone. Elsewhere this is just `f()` (the desktop's rayon already uses every core).
pub fn blocking<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    return web::blocking(f);
    #[cfg(not(all(target_arch = "wasm32", target_feature = "atomics")))]
    f()
}

/// Whether background threads exist (desktop, or the threaded browser build).
pub const THREADED: bool = cfg!(any(not(target_arch = "wasm32"), target_feature = "atomics"));

#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
pub use web::*;

#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
mod web {
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::OnceLock;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
export function sod_spawn_worker(glue, module, memory, ptr) {
  const src = `self.onmessage = async (e) => {
    const { glue, module, memory, ptr } = e.data;
    const m = await import(glue);
    m.initSync({ module, memory, thread_stack_size: 8 * 1024 * 1024 });
    m.sod_thread_start(ptr);
  };`;
  const url = URL.createObjectURL(new Blob([src], { type: 'text/javascript' }));
  const w = new Worker(url, { type: 'module', name: 'sodcomplex' });
  w.postMessage({ glue, module, memory, ptr });
}
export function sod_glue_url() {
  const l = document.querySelector('link[rel="modulepreload"][href$=".js"]');
  if (l) return l.href;
  const s = [...document.querySelectorAll('script[type="module"]')].map(s => s.textContent.match(/from\s+'([^']+\.js)'/)).find(m => m);
  return s ? new URL(s[1], location.href).href : '';
}
"#)]
    extern "C" {
        fn sod_spawn_worker(glue: &str, module: JsValue, memory: JsValue, ptr: u32);
        fn sod_glue_url() -> String;
    }

    /// Called in a new worker: run the closure `spawn` handed over.
    #[wasm_bindgen]
    pub fn sod_thread_start(ptr: u32) {
        let f = unsafe { Box::from_raw(ptr as *mut Box<dyn FnOnce() + Send>) };
        (*f)();
    }

    static GLUE: OnceLock<String> = OnceLock::new();

    /// Run `f` on a new Web Worker that shares this program's memory. Call it from the page's
    /// main thread (the workers are made there).
    pub fn spawn(f: impl FnOnce() + Send + 'static) {
        let glue = GLUE.get_or_init(sod_glue_url);
        let b: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(f));
        let ptr = Box::into_raw(b) as u32;
        sod_spawn_worker(glue, wasm_bindgen::module(), wasm_bindgen::memory(), ptr);
    }

    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    static POOL_READY: AtomicI32 = AtomicI32::new(0);
    /// A second pool, only for the work the page waits for (`blocking`), so that work never
    /// queues behind a long background job; the two share the cores while both are busy.
    static PAGE_POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    /// Page-pool workers that have started. A new worker only starts once the page's main
    /// thread is free again, so until one has, `blocking` must not wait for the pool.
    static READY: AtomicI32 = AtomicI32::new(0);

    /// The rayon pool of workers: one per CPU core (made on the main thread at start-up).
    pub fn pool() -> &'static rayon::ThreadPool {
        POOL.get().expect("the worker pool is made at start-up")
    }

    /// Make the worker pool. The main thread's own `par_iter`s keep running on the main thread
    /// alone, so it is set up as rayon's single-thread pool first.
    pub fn init() {
        let _ = rayon::current_num_threads();
        let n = web_sys::window().map(|w| w.navigator().hardware_concurrency() as usize).unwrap_or(4).clamp(2, 16);
        let make = |n: usize, ready: &'static AtomicI32| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .spawn_handler(move |t| {
                    spawn(move || {
                        ready.fetch_add(1, Ordering::SeqCst);
                        t.run()
                    });
                    Ok(())
                })
                .build()
                .expect("could not make the worker pool")
        };
        let _ = POOL.set(make(n, &POOL_READY));
        let _ = PAGE_POOL.set(make(n.min(8), &READY));
    }

    /// A wake-up call from the main thread to a waiting worker that never blocks the caller.
    #[derive(Default)]
    pub struct Signal(AtomicI32);

    impl Signal {
        /// The current count, to pass to `wait`.
        pub fn current(&self) -> i32 {
            self.0.load(Ordering::SeqCst)
        }
        /// Wake the waiting worker (from any thread).
        pub fn notify(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
            unsafe {
                core::arch::wasm32::memory_atomic_notify(self.0.as_ptr(), u32::MAX);
            }
        }
        /// Wait until `notify` is called after `seen` was read (workers only).
        pub fn wait(&self, seen: i32) {
            while self.0.load(Ordering::SeqCst) == seen {
                unsafe {
                    core::arch::wasm32::memory_atomic_wait32(self.0.as_ptr(), seen, -1);
                }
            }
        }
    }

    pub(super) fn blocking<R: Send, F: FnOnce() -> R + Send>(f: F) -> R {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;
        if web_sys::window().is_none() || READY.load(Ordering::SeqCst) == 0 {
            // on a worker, rayon uses the pool by itself; before the pool has started, the
            // main thread does the work alone (waiting for the pool would wait forever)
            return f();
        }
        // whoever claims the job first runs it: a pool worker, or the main thread itself if
        // no worker picks it up quickly (the pool may be busy with a background job)
        struct State {
            claimed: AtomicBool,
            done: AtomicBool,
        }
        let state = Arc::new(State { claimed: AtomicBool::new(false), done: AtomicBool::new(false) });
        let mut slot = Some(f);
        let mut out: Option<R> = None;
        let (slot_ptr, out_ptr) = (&mut slot as *mut Option<_> as usize, &mut out as *mut Option<R> as usize);
        fn run<F: FnOnce() -> R, R>(slot: usize, out: usize) {
            // SAFETY: only the claimant gets here, while the main thread is still inside
            // `blocking` (it waits for `done`), so both pointers are live and unshared.
            unsafe {
                let f = (*(slot as *mut Option<F>)).take().expect("claimed once");
                *(out as *mut Option<R>) = Some(f());
            }
        }
        let st = state.clone();
        let runner: fn(usize, usize) = run::<F, R>;
        PAGE_POOL.get().expect("made at start-up").spawn(move || {
            if !st.claimed.swap(true, Ordering::AcqRel) {
                runner(slot_ptr, out_ptr);
                st.done.store(true, Ordering::Release);
            }
        });
        let t0 = js_sys::Date::now();
        while !state.claimed.load(Ordering::Acquire) && js_sys::Date::now() - t0 < 200.0 {
            std::hint::spin_loop();
        }
        if !state.claimed.swap(true, Ordering::AcqRel) {
            runner(slot_ptr, out_ptr);
        } else {
            while !state.done.load(Ordering::Acquire) {
                std::hint::spin_loop();
            }
        }
        out.expect("the job finished")
    }

    type Task = Box<dyn FnOnce() + Send>;
    static TASKS: OnceLock<(std::sync::Mutex<Vec<Task>>, Signal)> = OnceLock::new();

    /// Run a one-off background job (an export) on the task thread, inside the pool.
    pub fn run_task(f: impl FnOnce() + Send + 'static) {
        use super::PLock;
        let first = TASKS.get().is_none();
        let (q, sig) = TASKS.get_or_init(|| (std::sync::Mutex::new(Vec::new()), Signal::default()));
        if first {
            spawn(move || loop {
                let seen = sig.current();
                let next = { q.plock().pop() };
                match next {
                    Some(t) => pool().install(t),
                    None => sig.wait(seen),
                }
            });
        }
        q.plock().insert(0, Box::new(f));
        sig.notify();
    }
}
