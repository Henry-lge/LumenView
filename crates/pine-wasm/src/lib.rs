//! The Pine engine for the page's worker (`web/src/pine/worker.ts`).
//!
//! The worker asks for room with `job_room` and `number_room`, writes the job
//! and the candles there, calls `answer` and reads `text_len` bytes of JSON.
//! After a trap, `panic_text` says what went wrong.

use lumenview_pine::Engine;
use std::cell::{Cell, RefCell};

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::default();
    static JOB: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static NUMBERS: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    static ANSWER: RefCell<String> = const { RefCell::new(String::new()) };
    static PANIC: RefCell<String> = const { RefCell::new(String::new()) };
    static LEN: Cell<usize> = const { Cell::new(0) };
}

/// Room for a job of `len` bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn job_room(len: usize) -> *mut u8 {
    JOB.with_borrow_mut(|job| {
        job.clear();
        job.resize(len, 0);
        job.as_mut_ptr()
    })
}

/// Room for `len` numbers.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn number_room(len: usize) -> *mut f64 {
    NUMBERS.with_borrow_mut(|numbers| {
        numbers.clear();
        numbers.resize(len, 0.0);
        numbers.as_mut_ptr()
    })
}

/// Does the job and returns where the answer is.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn answer() -> *const u8 {
    std::panic::set_hook(Box::new(|info| PANIC.with_borrow_mut(|text| *text = info.to_string())));
    let text = JOB.with_borrow(|job| {
        NUMBERS.with_borrow(|numbers| {
            ENGINE.with_borrow_mut(|engine| engine.answer(&String::from_utf8_lossy(job), numbers))
        })
    });
    LEN.set(text.len());
    ANSWER.with_borrow_mut(|answer| {
        *answer = text;
        answer.as_ptr()
    })
}

/// What a panic said, if there was one.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn panic_text() -> *const u8 {
    PANIC.with_borrow(|text| {
        LEN.set(text.len());
        text.as_ptr()
    })
}

/// How long the last text is, in bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn text_len() -> usize {
    LEN.get()
}
