//! Explicit GPIO grants owned by one local Host execution.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    time::Instant,
};

const MAX_BINDINGS: usize = 512;
const MAX_SCOPE_DEPTH: usize = 128;
const MAX_ID_BYTES: usize = 128;
const MAX_ENDPOINT_BYTES: usize = 256;

type Read = Box<dyn FnMut() -> Result<bool, String>>;
type Write = Box<dyn FnMut(bool) -> Result<(), String>>;
type Configure = Box<dyn FnOnce() -> Result<(), String>>;

#[cfg(any(target_os = "linux", test))]
mod broker;
#[cfg(target_os = "linux")]
pub use broker::ResourceBroker;
#[cfg(target_os = "linux")]
pub(crate) use broker::RunWindow;
pub mod protocol;

#[cfg(target_os = "linux")]
pub(crate) mod linux_device;
#[cfg(target_os = "linux")]
mod local;
#[cfg(target_os = "linux")]
mod serial;

/// The exact Driver occurrence and its authored requirement in the selected System.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Requirement {
    pub occurrence: Vec<String>,
    pub id: String,
}

/// An already selected local endpoint and its operation supplied by the Host.
pub struct Binding {
    pub requirement: Requirement,
    /// Stable identity supplied by the backend for this exclusive endpoint.
    pub endpoint: String,
    pub gpio: Gpio,
}

/// The direction and local safe output policy of a binding.
pub enum Gpio {
    Input(Read),
    Output { write: Write, safe: bool },
}

/// A single local runner's resource authority, independent of application objects.
#[derive(Default)]
pub struct GpioOwner {
    current: Weak<Cell<Phase>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Cold,
    Active,
    Retiring,
    Retired,
}

enum Operation {
    Input(Rc<RefCell<Read>>),
    Output(Rc<RefCell<Output>>),
}

struct Output {
    write: Write,
    safe: bool,
    expires: Option<Instant>,
}

struct Grant {
    endpoint: String,
    operation: Operation,
    configure: Option<Configure>,
    assigned: bool,
}

/// Owns the execution's revocation and teardown authority.
pub struct GpioLease {
    phase: Rc<Cell<Phase>>,
    grants: BTreeMap<Requirement, Grant>,
}

/// Cold grant selection for assembly. This access cannot activate the lease.
#[cfg(any(target_os = "linux", test))]
pub struct GpioGrantAccess<'a>(&'a mut GpioLease);

/// One granted GPIO input for use by one occurrence.
pub struct GpioInput {
    phase: Rc<Cell<Phase>>,
    read: Weak<RefCell<Read>>,
}

/// One granted GPIO output for use by one occurrence.
pub struct GpioOutput {
    phase: Rc<Cell<Phase>>,
    output: Weak<RefCell<Output>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AccessError {
    Inactive,
    Expired,
    Backend(String),
}

/// One endpoint whose safe write failed during retirement.
#[derive(Debug, PartialEq, Eq)]
pub struct ReleaseFailure {
    pub requirement: Requirement,
    pub endpoint: String,
    pub error: String,
}

impl GpioOwner {
    /// Validate a complete local binding selection and create a cold lease.
    pub fn admit(
        &mut self,
        bindings: impl IntoIterator<Item = Binding>,
    ) -> Result<GpioLease, String> {
        self.admit_reserved(bindings.into_iter().map(|binding| (binding, None)))
    }

    fn require_available(&self) -> Result<(), String> {
        if self
            .current
            .upgrade()
            .is_some_and(|phase| phase.get() != Phase::Retired)
        {
            return Err("This Host already owns a GPIO lease.".into());
        }
        Ok(())
    }

    fn admit_reserved(
        &mut self,
        bindings: impl IntoIterator<Item = (Binding, Option<Configure>)>,
    ) -> Result<GpioLease, String> {
        self.require_available()?;
        let mut grants = BTreeMap::new();
        let mut endpoints = BTreeSet::new();
        for (binding, configure) in bindings {
            let Binding {
                requirement,
                endpoint,
                gpio,
            } = binding;
            if grants.len() == MAX_BINDINGS {
                return Err(format!(
                    "A GPIO lease allows at most {MAX_BINDINGS} bindings."
                ));
            }
            if !valid_requirement(&requirement) {
                return Err("Invalid scoped GPIO requirement.".into());
            }
            if endpoint.is_empty()
                || endpoint.len() > MAX_ENDPOINT_BYTES
                || endpoint.chars().any(char::is_control)
            {
                return Err(format!("Invalid GPIO endpoint for {requirement:?}."));
            }
            if grants.contains_key(&requirement) {
                return Err(format!("Duplicate GPIO requirement {requirement:?}."));
            }
            if !endpoints.insert(endpoint.clone()) {
                return Err(format!("GPIO endpoint {endpoint:?} already has a binding."));
            }
            let operation = match gpio {
                Gpio::Input(read) => Operation::Input(Rc::new(RefCell::new(read))),
                Gpio::Output { write, safe } => Operation::Output(Rc::new(RefCell::new(Output {
                    write,
                    safe,
                    expires: None,
                }))),
            };
            grants.insert(
                requirement,
                Grant {
                    endpoint,
                    operation,
                    configure,
                    assigned: false,
                },
            );
        }
        let phase = Rc::new(Cell::new(Phase::Cold));
        self.current = Rc::downgrade(&phase);
        Ok(GpioLease { phase, grants })
    }
}

fn valid_requirement(requirement: &Requirement) -> bool {
    let valid_id = |part: &str| {
        !part.is_empty()
            && part.len() <= MAX_ID_BYTES
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    requirement.occurrence.len() <= MAX_SCOPE_DEPTH
        && requirement.occurrence.iter().all(|part| valid_id(part))
        && valid_id(&requirement.id)
}

impl GpioLease {
    /// Admit exactly the application's authored grants and bind them without enabling I/O.
    #[cfg(any(target_os = "linux", test))]
    pub fn prepare<T>(
        mut self,
        expected: &[(&[&str], &str)],
        bind: impl FnOnce(GpioGrantAccess<'_>) -> Result<T, String>,
    ) -> Result<(T, Self), String> {
        if self.phase.get() != Phase::Cold || self.grants.values().any(|grant| grant.assigned) {
            return Err("Hardware preparation requires unused, cold GPIO grants.".into());
        }
        if expected.len() > MAX_BINDINGS {
            return Err(format!(
                "A hardware application allows at most {MAX_BINDINGS} GPIO grants."
            ));
        }
        let requirements = expected
            .iter()
            .map(|(occurrence, id)| scoped_requirement(occurrence, id))
            .collect::<BTreeSet<_>>();
        if requirements.len() != expected.len() {
            return Err("The hardware application declares duplicate GPIO requirements.".into());
        }
        if let Some(missing) = requirements
            .iter()
            .find(|key| !self.grants.contains_key(*key))
        {
            return Err(format!("Missing GPIO grant for {missing:?}."));
        }
        if let Some(extra) = self.grants.keys().find(|key| !requirements.contains(*key)) {
            return Err(format!("Unexpected GPIO grant for {extra:?}."));
        }
        let application = bind(GpioGrantAccess(&mut self))?;
        self.require_assigned()?;
        Ok((application, self))
    }

    /// Transfer this exact input to the owning occurrence's resource adapter.
    pub fn take_input(&mut self, requirement: &Requirement) -> Result<GpioInput, String> {
        let grant = self.available(requirement)?;
        let Operation::Input(read) = &grant.operation else {
            return Err(format!("GPIO requirement {requirement:?} is not an input."));
        };
        let read = Rc::downgrade(read);
        grant.assigned = true;
        Ok(GpioInput {
            phase: Rc::clone(&self.phase),
            read,
        })
    }

    /// Transfer this exact output to the owning occurrence's resource adapter.
    pub fn take_output(&mut self, requirement: &Requirement) -> Result<GpioOutput, String> {
        let grant = self.available(requirement)?;
        let Operation::Output(output) = &grant.operation else {
            return Err(format!(
                "GPIO requirement {requirement:?} is not an output."
            ));
        };
        let output = Rc::downgrade(output);
        grant.assigned = true;
        Ok(GpioOutput {
            phase: Rc::clone(&self.phase),
            output,
        })
    }

    fn available(&mut self, requirement: &Requirement) -> Result<&mut Grant, String> {
        if self.phase.get() != Phase::Cold {
            return Err("GPIO grants can only be assigned before activation.".into());
        }
        self.grants
            .get_mut(requirement)
            .filter(|grant| !grant.assigned)
            .ok_or_else(|| {
                format!("GPIO requirement {requirement:?} is missing or already assigned.")
            })
    }

    /// Enable the assigned handles after the owner has completed initialization.
    pub fn activate(&mut self) -> Result<(), String> {
        if self.phase.get() != Phase::Cold {
            return Err("Only a cold GPIO lease can be activated.".into());
        }
        self.require_assigned()?;
        for (requirement, grant) in &mut self.grants {
            if let Some(configure) = grant.configure.take()
                && let Err(error) = configure()
            {
                let occurrence = requirement.occurrence.join("/");
                let diagnostic = format!(
                    "Cannot activate GPIO {occurrence}/{} on {}: {error}",
                    requirement.id, grant.endpoint
                );
                // Earlier outputs already start at their safe values, and no
                // application handle has obtained authority to change them.
                self.release();
                return Err(diagnostic);
            }
        }
        self.phase.set(Phase::Active);
        Ok(())
    }

    fn require_assigned(&self) -> Result<(), String> {
        if let Some((requirement, _)) = self.grants.iter().find(|(_, grant)| !grant.assigned) {
            return Err(format!(
                "GPIO grant for {requirement:?} has not been assigned."
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn next_output_expiry(&self) -> Option<Instant> {
        self.grants
            .values()
            .filter_map(|grant| match &grant.operation {
                Operation::Output(output) => output.borrow().expires,
                Operation::Input(_) => None,
            })
            .min()
    }

    #[cfg(target_os = "linux")]
    fn expire_outputs(&self, now: Instant) -> Result<(), String> {
        let mut failures = Vec::new();
        for (requirement, grant) in &self.grants {
            if let Operation::Output(output) = &grant.operation {
                let mut output = output.borrow_mut();
                if output.expires.is_some_and(|deadline| deadline <= now)
                    && let Err(error) = output.restore_safe()
                {
                    failures.push(format!(
                        "Cannot restore safe GPIO {}/{} on {} after expiry: {error}",
                        requirement.occurrence.join("/"),
                        requirement.id,
                        grant.endpoint,
                    ));
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }

    /// Revoke the handles first, then apply all safe outputs if the lease was active.
    /// Returns every failed safe write. Use this explicitly to observe teardown failures.
    pub fn release(&mut self) -> Vec<ReleaseFailure> {
        let activated = match self.phase.get() {
            Phase::Cold => false,
            Phase::Retiring | Phase::Retired => return Vec::new(),
            Phase::Active => true,
        };
        self.phase.set(Phase::Retiring);
        let mut failures = Vec::new();
        if activated {
            for (requirement, grant) in &self.grants {
                if let Operation::Output(output) = &grant.operation
                    && let Err(error) = output.borrow_mut().restore_safe()
                {
                    failures.push(ReleaseFailure {
                        requirement: requirement.clone(),
                        endpoint: grant.endpoint.clone(),
                        error,
                    });
                }
            }
        }
        self.grants.clear();
        self.phase.set(Phase::Retired);
        failures
    }
}

#[cfg(any(target_os = "linux", test))]
impl GpioGrantAccess<'_> {
    pub(crate) fn gpio_input(
        &mut self,
        occurrence: &[&str],
        id: &str,
    ) -> Result<GpioInput, String> {
        self.0.take_input(&scoped_requirement(occurrence, id))
    }

    pub(crate) fn gpio_output(
        &mut self,
        occurrence: &[&str],
        id: &str,
    ) -> Result<GpioOutput, String> {
        self.0.take_output(&scoped_requirement(occurrence, id))
    }
}

#[cfg(any(target_os = "linux", test))]
fn scoped_requirement(occurrence: &[&str], id: &str) -> Requirement {
    Requirement {
        occurrence: occurrence.iter().map(|element| (*element).into()).collect(),
        id: id.into(),
    }
}

impl Drop for GpioLease {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

impl GpioInput {
    pub fn read(&mut self) -> Result<bool, AccessError> {
        if self.phase.get() != Phase::Active {
            return Err(AccessError::Inactive);
        }
        let input = self.read.upgrade().ok_or(AccessError::Inactive)?;
        let mut read = input
            .try_borrow_mut()
            .map_err(|_| AccessError::Backend("GPIO endpoint is busy".into()))?;
        read().map_err(AccessError::Backend)
    }
}

impl GpioOutput {
    pub fn write_until(&mut self, value: bool, deadline: Instant) -> Result<(), AccessError> {
        if self.phase.get() != Phase::Active {
            return Err(AccessError::Inactive);
        }
        let output = self.output.upgrade().ok_or(AccessError::Inactive)?;
        let mut output = output
            .try_borrow_mut()
            .map_err(|_| AccessError::Backend("GPIO endpoint is busy".into()))?;
        if Instant::now() >= deadline {
            return Err(AccessError::Expired);
        }
        (output.write)(value).map_err(AccessError::Backend)?;
        output.expires = (value != output.safe).then_some(deadline);
        Ok(())
    }
}

impl Output {
    fn restore_safe(&mut self) -> Result<(), String> {
        (self.write)(self.safe)?;
        self.expires = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn live_deadline() -> Instant {
        Instant::now() + Duration::from_secs(30)
    }

    fn requirement(occurrence: &str, id: &str) -> Requirement {
        Requirement {
            occurrence: vec![occurrence.into(), "panel".into()],
            id: id.into(),
        }
    }

    fn input(
        side: &str,
        endpoint: &str,
        read: impl FnMut() -> Result<bool, String> + 'static,
    ) -> Binding {
        Binding {
            requirement: requirement(side, "switch"),
            endpoint: endpoint.into(),
            gpio: Gpio::Input(Box::new(read)),
        }
    }

    fn output(
        side: &str,
        endpoint: &str,
        safe: bool,
        write: impl FnMut(bool) -> Result<(), String> + 'static,
    ) -> Binding {
        Binding {
            requirement: requirement(side, "lamp"),
            endpoint: endpoint.into(),
            gpio: Gpio::Output {
                write: Box::new(write),
                safe,
            },
        }
    }

    #[test]
    fn exact_occurrences_get_cold_single_use_handles_and_revoke_on_release() {
        let reads = Rc::new(Cell::new(0));
        let writes = Rc::new(RefCell::new(Vec::new()));
        let captured_resource = Rc::new(());
        let mut owner = GpioOwner::default();
        let mut lease = owner
            .admit([
                input("left", "input-1", {
                    let reads = Rc::clone(&reads);
                    let resource = Rc::clone(&captured_resource);
                    move || {
                        reads.set(reads.get() + 1);
                        Ok(Rc::strong_count(&resource) == 2)
                    }
                }),
                input("right", "input-2", {
                    let reads = Rc::clone(&reads);
                    move || {
                        reads.set(reads.get() + 1);
                        Ok(false)
                    }
                }),
                output("left", "output-1", false, {
                    let writes = Rc::clone(&writes);
                    move |value| {
                        writes.borrow_mut().push(("left", value));
                        Ok(())
                    }
                }),
                output("right", "output-2", true, {
                    let writes = Rc::clone(&writes);
                    move |value| {
                        writes.borrow_mut().push(("right", value));
                        Ok(())
                    }
                }),
            ])
            .unwrap();

        assert!(owner.admit([]).is_err());
        assert!(lease.activate().is_err());
        assert!(lease.take_output(&requirement("left", "switch")).is_err());
        assert!(lease.take_input(&requirement("unknown", "switch")).is_err());
        let mut left = lease.take_input(&requirement("left", "switch")).unwrap();
        let mut right = lease.take_input(&requirement("right", "switch")).unwrap();
        let mut lamp_left = lease.take_output(&requirement("left", "lamp")).unwrap();
        let mut lamp_right = lease.take_output(&requirement("right", "lamp")).unwrap();
        assert!(lease.take_input(&requirement("left", "switch")).is_err());
        assert_eq!(left.read(), Err(AccessError::Inactive));
        assert_eq!(
            lamp_left.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert_eq!(reads.get(), 0);
        assert!(writes.borrow().is_empty());

        lease.activate().unwrap();
        assert!(owner.admit([]).is_err());
        assert_eq!(left.read(), Ok(true));
        assert_eq!(right.read(), Ok(false));
        lamp_left.write_until(true, live_deadline()).unwrap();
        lamp_right.write_until(false, live_deadline()).unwrap();
        assert!(lease.release().is_empty());
        assert_eq!(Rc::strong_count(&captured_resource), 1);
        assert!(lease.release().is_empty());
        assert_eq!(
            writes.borrow().as_slice(),
            [
                ("left", true),
                ("right", false),
                ("left", false),
                ("right", true)
            ]
        );
        assert!(lease.activate().is_err());

        let mut next = owner
            .admit([input("left", "input-1", || Ok(false))])
            .unwrap();
        let mut new = next.take_input(&requirement("left", "switch")).unwrap();
        next.activate().unwrap();
        assert_eq!(new.read(), Ok(false));
        assert_eq!(left.read(), Err(AccessError::Inactive));
        assert_eq!(
            lamp_left.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn named_hardware_preparation_is_exact_and_cold_even_on_failure() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let binding = || {
            output("left", "lamp-line", false, {
                let calls = Rc::clone(&calls);
                move |on| {
                    calls.borrow_mut().push(on);
                    Ok(())
                }
            })
        };
        let mut owner = GpioOwner::default();
        let scope = ["left", "panel"];
        let requested = [(&scope[..], "lamp")];

        let missing = owner.admit([]).unwrap().prepare(&requested, |_| Ok(()));
        assert!(missing.err().unwrap().contains("Missing GPIO grant"));
        let extra = owner.admit([binding()]).unwrap().prepare(&[], |_| Ok(()));
        assert!(extra.err().unwrap().contains("Unexpected GPIO grant"));
        let omitted = owner
            .admit([binding()])
            .unwrap()
            .prepare(&requested, |_| Ok(()));
        assert!(omitted.err().unwrap().contains("has not been assigned"));
        let wrong = owner
            .admit([binding()])
            .unwrap()
            .prepare(&requested, |mut access| access.gpio_input(&scope, "lamp"));
        assert!(wrong.err().unwrap().contains("is not an input"));
        assert!(calls.borrow().is_empty());

        let reads = Rc::new(Cell::new(0));
        let switch = input("left", "switch-line", {
            let reads = Rc::clone(&reads);
            move || {
                let count = reads.get();
                reads.set(count + 1);
                if count == 0 {
                    Ok(true)
                } else {
                    Err("input failure".into())
                }
            }
        });
        let ((mut switch, mut lamp), mut lease) = owner
            .admit([binding(), switch])
            .unwrap()
            .prepare(
                &[(&scope[..], "lamp"), (&scope[..], "switch")],
                |mut access| {
                    Ok((
                        access.gpio_input(&scope, "switch")?,
                        access.gpio_output(&scope, "lamp")?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            lamp.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert_eq!(switch.read(), Err(AccessError::Inactive));
        assert_eq!(reads.get(), 0);
        assert!(calls.borrow().is_empty());
        lease.activate().unwrap();
        assert_eq!(switch.read(), Ok(true));
        assert_eq!(
            switch.read(),
            Err(AccessError::Backend("input failure".into()))
        );
        lamp.write_until(true, live_deadline()).unwrap();
        assert!(lease.release().is_empty());
        assert_eq!(
            lamp.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert_eq!(switch.read(), Err(AccessError::Inactive));
        assert_eq!(reads.get(), 2);
        assert_eq!(calls.borrow().as_slice(), [true, false]);
    }

    #[test]
    fn failed_backend_configuration_retires_the_entire_lease_before_io() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let bound = |side: &'static str| {
            let resource = Rc::new(());
            let binding = output(side, side, false, {
                let resource = Rc::clone(&resource);
                let calls = Rc::clone(&calls);
                move |_| {
                    let _resource = &resource;
                    calls.borrow_mut().push((side, "write"));
                    Ok(())
                }
            });
            let configure: Configure = {
                let calls = Rc::clone(&calls);
                Box::new(move || {
                    calls.borrow_mut().push((side, "configure"));
                    if side == "middle" {
                        return Err("line configuration rejected".into());
                    }
                    Ok(())
                })
            };
            (binding, configure, Rc::downgrade(&resource))
        };
        let (left, first, left_resource) = bound("left");
        let (middle, failure, middle_resource) = bound("middle");
        let (right, later, right_resource) = bound("right");
        let mut owner = GpioOwner::default();
        let lease = owner
            .admit_reserved([
                (left, Some(first)),
                (middle, Some(failure)),
                (right, Some(later)),
            ])
            .unwrap();
        let scope = |side| [side, "panel"];
        let left = scope("left");
        let middle = scope("middle");
        let right = scope("right");
        let (mut output, mut lease) = lease
            .prepare(
                &[(&left, "lamp"), (&middle, "lamp"), (&right, "lamp")],
                |mut access| {
                    let output = access.gpio_output(&left, "lamp")?;
                    let _middle = access.gpio_output(&middle, "lamp")?;
                    let _right = access.gpio_output(&right, "lamp")?;
                    Ok(output)
                },
            )
            .unwrap();
        assert_eq!(
            output.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert!(calls.borrow().is_empty());
        let error = lease.activate().unwrap_err();
        assert!(error.contains("middle/panel/lamp"), "{error}");
        assert!(error.contains("line configuration rejected"), "{error}");
        assert_eq!(
            output.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert!(lease.activate().is_err());
        assert!(lease.release().is_empty());
        assert_eq!(
            calls.borrow().as_slice(),
            [("left", "configure"), ("middle", "configure")]
        );
        assert!(left_resource.upgrade().is_none());
        assert!(middle_resource.upgrade().is_none());
        assert!(right_resource.upgrade().is_none());
        assert!(owner.admit([]).is_ok());
    }

    #[test]
    fn conflicting_bindings_and_cold_release_have_zero_io() {
        let mut owner = GpioOwner::default();
        let writes = Rc::new(Cell::new(0));
        let left = || {
            output("left", "line", false, {
                let writes = Rc::clone(&writes);
                move |_| {
                    writes.set(writes.get() + 1);
                    Ok(())
                }
            })
        };
        let same_endpoint = input("right", "line", || unreachable!());
        assert!(owner.admit([left(), same_endpoint]).is_err());
        let same_requirement = output("left", "other-line", true, |_| unreachable!());
        assert!(owner.admit([left(), same_requirement]).is_err());
        let mut lease = owner.admit([left()]).unwrap();
        let mut lamp = lease.take_output(&requirement("left", "lamp")).unwrap();
        assert_eq!(
            lamp.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert!(lease.release().is_empty());
        assert_eq!(
            lamp.write_until(true, live_deadline()),
            Err(AccessError::Inactive)
        );
        assert_eq!(writes.get(), 0);
    }

    #[test]
    fn release_revokes_first_and_attempts_all_safe_writes_even_after_a_failure() {
        let stale_input = Rc::new(RefCell::new(None::<GpioInput>));
        let writes = Rc::new(RefCell::new(Vec::new()));
        let mut owner = GpioOwner::default();
        let mut lease = owner
            .admit([
                input("left", "input", || unreachable!()),
                output("left", "pin-1", false, {
                    let writes = Rc::clone(&writes);
                    let stale_input = Rc::clone(&stale_input);
                    move |safe| {
                        assert_eq!(
                            stale_input.borrow_mut().as_mut().unwrap().read(),
                            Err(AccessError::Inactive)
                        );
                        writes.borrow_mut().push(("pin-1", safe));
                        Err("fixture fault".into())
                    }
                }),
                output("right", "pin-2", true, {
                    let writes = Rc::clone(&writes);
                    move |safe| {
                        writes.borrow_mut().push(("pin-2", safe));
                        Ok(())
                    }
                }),
            ])
            .unwrap();
        *stale_input.borrow_mut() = Some(lease.take_input(&requirement("left", "switch")).unwrap());
        let _left = lease.take_output(&requirement("left", "lamp")).unwrap();
        let _right = lease.take_output(&requirement("right", "lamp")).unwrap();
        lease.activate().unwrap();
        assert_eq!(
            lease.release(),
            [ReleaseFailure {
                requirement: requirement("left", "lamp"),
                endpoint: "pin-1".into(),
                error: "fixture fault".into(),
            }]
        );
        drop(lease);
        assert_eq!(
            writes.borrow().as_slice(),
            [("pin-1", false), ("pin-2", true)]
        );
    }
}
