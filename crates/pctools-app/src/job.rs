//! A piece of work running on a background thread, polled once per frame.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use eframe::egui;

#[derive(Default)]
pub enum Job<T> {
    #[default]
    Idle,
    Running {
        rx: Receiver<T>,
        started: Instant,
    },
    Done(T),
}

impl<T: Send + 'static> Job<T> {
    /// Starts `work` on its own thread. The window repaints when it finishes.
    pub fn spawn(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
        Job::Running {
            rx,
            started: Instant::now(),
        }
    }

    /// Moves a finished result into `Done`. Call once per frame.
    pub fn poll(&mut self) {
        if let Job::Running { rx, .. } = self {
            match rx.try_recv() {
                Ok(value) => *self = Job::Done(value),
                Err(TryRecvError::Empty) => {}
                // The worker panicked; go back to idle so the user can retry.
                Err(TryRecvError::Disconnected) => *self = Job::Idle,
            }
        }
    }

    /// Never started, or its thread went away without an answer.
    pub fn is_idle(&self) -> bool {
        matches!(self, Job::Idle)
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Job::Running { .. })
    }

    pub fn done(&self) -> Option<&T> {
        match self {
            Job::Done(value) => Some(value),
            _ => None,
        }
    }

    pub fn done_mut(&mut self) -> Option<&mut T> {
        match self {
            Job::Done(value) => Some(value),
            _ => None,
        }
    }

    pub fn elapsed_secs(&self) -> Option<f32> {
        match self {
            Job::Running { started, .. } => Some(started.elapsed().as_secs_f32()),
            _ => None,
        }
    }
}
