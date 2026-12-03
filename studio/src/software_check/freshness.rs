//! Recheck a captured compiler input closure off the UI thread.
use super::Job;
use crate::powered::build::{CheckedInputs, ReviewedInputs};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(1);

pub(super) struct RustFreshness {
    inputs: CheckedInputs,
    validation: Validation,
}

enum Validation {
    Verified(Instant, Option<Arc<ReviewedInputs>>),
    Checking(Job<(Instant, Option<Arc<ReviewedInputs>>)>),
    Outdated,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Verified,
    Checking,
    Outdated,
}

impl RustFreshness {
    pub(super) fn new(inputs: CheckedInputs) -> Self {
        Self {
            inputs,
            validation: Validation::Verified(Instant::now(), None),
        }
    }

    /// Prepare an exact compiled-byte witness off-thread for later transaction admission.
    pub(super) fn reviewed(inputs: CheckedInputs) -> Result<Self, String> {
        let review = inputs.reviewed_files()?;
        Ok(Self {
            inputs,
            validation: Validation::Verified(Instant::now(), Some(Arc::new(review))),
        })
    }

    pub(super) fn reviewed_inputs(&self) -> Option<Arc<ReviewedInputs>> {
        match &self.validation {
            Validation::Verified(at, review) if at.elapsed() < INTERVAL => review.clone(),
            _ => None,
        }
    }

    pub(super) fn status(&self) -> Status {
        match &self.validation {
            Validation::Verified(at, _) if at.elapsed() < INTERVAL => Status::Verified,
            Validation::Verified(..) | Validation::Checking(_) => Status::Checking,
            Validation::Outdated => Status::Outdated,
        }
    }

    pub(super) fn time_until_review(&self) -> Option<Duration> {
        match &self.validation {
            Validation::Verified(at, _) => Some(INTERVAL.saturating_sub(at.elapsed())),
            Validation::Checking(_) | Validation::Outdated => None,
        }
    }

    pub(super) fn poll(&mut self) {
        match &mut self.validation {
            Validation::Verified(at, review) if at.elapsed() >= INTERVAL => {
                let inputs = self.inputs.clone();
                let retain_review = review.is_some();
                self.validation = Validation::Checking(Job::spawn(move |_| {
                    let review = if retain_review {
                        Some(Arc::new(inputs.reviewed_files()?))
                    } else {
                        if inputs.changed() {
                            return Err("Rust inputs changed.".into());
                        }
                        None
                    };
                    Ok((Instant::now(), review))
                }));
            }
            Validation::Checking(job) => {
                if let Some(result) = job.poll() {
                    self.validation = match result {
                        Ok((checked, review)) => Validation::Verified(checked, review),
                        Err(_) => Validation::Outdated,
                    };
                }
            }
            _ => {}
        }
    }

    #[cfg(test)]
    pub(super) fn expire(&mut self) {
        if let Validation::Verified(at, _) = &mut self.validation {
            *at = Instant::now() - INTERVAL;
        }
    }
}
