use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};

use crate::{CancelToken, OcrError, TextLayer};

#[derive(Default)]
struct State {
    result: Option<Result<TextLayer, OcrError>>,
    waker: Option<Waker>,
}

/// A background OCR job started with [`crate::Ocr::spawn`]. Await it (any
/// executor), or block on [`OcrTask::wait`]. Dropping it does not cancel;
/// call [`OcrTask::cancel`].
pub struct OcrTask {
    shared: Arc<(Mutex<State>, Condvar)>,
    cancel: CancelToken,
}

pub(crate) fn spawn(cancel: CancelToken, f: impl FnOnce() -> Result<TextLayer, OcrError> + Send + 'static) -> OcrTask {
    let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
    let s2 = shared.clone();
    std::thread::Builder::new()
        .name("reader-ocr".into())
        .spawn(move || {
            let r = f();
            let (lock, cv) = &*s2;
            let mut st = lock.lock().unwrap();
            st.result = Some(r);
            if let Some(w) = st.waker.take() {
                w.wake();
            }
            cv.notify_all();
        })
        .expect("spawn OCR thread");
    OcrTask { shared, cancel }
}

impl OcrTask {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    pub fn is_finished(&self) -> bool {
        self.shared.0.lock().unwrap().result.is_some()
    }

    /// Block until the job finishes.
    pub fn wait(self) -> Result<TextLayer, OcrError> {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap();
        loop {
            if let Some(r) = st.result.take() {
                return r;
            }
            st = cv.wait(st).unwrap();
        }
    }
}

impl Future for OcrTask {
    type Output = Result<TextLayer, OcrError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut st = self.shared.0.lock().unwrap();
        match st.result.take() {
            Some(r) => Poll::Ready(r),
            None => {
                st.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}
