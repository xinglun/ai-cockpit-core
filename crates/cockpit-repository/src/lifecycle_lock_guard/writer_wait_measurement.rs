use std::cell::RefCell;
use std::time::Duration;

const MAX_SAMPLES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriterWaitSample {
    pub elapsed: Duration,
    pub contended: bool,
    pub acquired: bool,
}

#[derive(Debug, Default)]
pub struct WriterWaitCapture {
    pub samples: Vec<WriterWaitSample>,
    pub truncated: bool,
}

thread_local! {
    static CAPTURE: RefCell<Option<WriterWaitCapture>> = const { RefCell::new(None) };
}

struct Boundary(Option<WriterWaitCapture>);

impl Drop for Boundary {
    fn drop(&mut self) {
        CAPTURE.replace(self.0.take());
    }
}

pub fn collect_writer_waits<T>(operation: impl FnOnce() -> T) -> (T, WriterWaitCapture) {
    let boundary = Boundary(CAPTURE.replace(Some(WriterWaitCapture::default())));
    let output = operation();
    let capture = CAPTURE.take().unwrap_or_default();
    drop(boundary);
    (output, capture)
}

pub(super) fn record(sample: impl FnOnce() -> WriterWaitSample) {
    CAPTURE.with_borrow_mut(|slot| {
        if let Some(capture) = slot {
            if capture.samples.len() < MAX_SAMPLES {
                capture.samples.push(sample());
            } else {
                capture.truncated = true;
            }
        }
    });
}
