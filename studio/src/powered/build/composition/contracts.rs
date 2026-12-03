// Type witnesses used by Cargo Check. No program instance or callback runs here.
use phoxal::{
    behavior::Behavior,
    capabilities::camera::{CameraIn, CameraOut, Format},
    payload::{Payload, Revision},
    port::{CommandIn, CommandOut, EventIn, EventOut, StateIn, StateOut},
};

trait Output {
    type Message;
    type Protocol;
}
trait Input {
    type Message;
    type Protocol;
}

macro_rules! protocol {
    ($name:ident, $output:ident, $input:ident) => {
        struct $name;
        impl<T: Payload> Output for $output<T> {
            type Message = T;
            type Protocol = $name;
        }
        impl<T: Payload> Input for $input<T> {
            type Message = T;
            type Protocol = $name;
        }
    };
}
protocol!(State, StateOut, StateIn);
protocol!(Event, EventOut, EventIn);

struct Command;
impl<T: Payload> Output for CommandOut<T> {
    type Message = T;
    type Protocol = Command;
}
impl<T: Payload, const CONTINUOUS: bool> Input for CommandIn<T, CONTINUOUS> {
    type Message = T;
    type Protocol = Command;
}

struct Camera;
impl<F: Format> Output for CameraOut<F> {
    type Message = F;
    type Protocol = Camera;
}
impl<F: Format> Input for CameraIn<F> {
    type Message = F;
    type Protocol = Camera;
}

#[allow(dead_code)]
fn require_behavior<T: Behavior>() {}

#[allow(dead_code)]
fn connect<From, To>(_: &From, _: &To)
where
    From: Output,
    To: Input<Message = From::Message, Protocol = From::Protocol>,
{
}

#[allow(dead_code)]
fn connect_command<T: Payload, const CONTINUOUS: bool>(_: &CommandOut<T>, _: &CommandIn<T, CONTINUOUS>) {}

trait FanOut {}
impl FanOut for State {}
impl FanOut for Event {}
impl FanOut for Camera {}

trait ScenarioObservable {}
impl ScenarioObservable for State {}
impl ScenarioObservable for Event {}

#[allow(dead_code)]
fn observe<From, To>(_: &From, _: &To)
where
    From: Output,
    From::Protocol: ScenarioObservable,
    To: Input<Message = From::Message, Protocol = From::Protocol>,
{
}

#[allow(dead_code)]
fn connect_confirmed<From, To>(_: &From, _: &To)
where
    From: Output,
    To: Input<Protocol = From::Protocol>,
{
}

#[allow(dead_code)]
fn require_fan_out<From: Output>(_: &From)
where
    From::Protocol: FanOut,
{
}

#[allow(dead_code)]
struct SemanticConfirmation<const REVISION: u128>;

#[allow(dead_code)]
const fn confirmed_revision(
    from_fields: &'static [phoxal::port::NamedPort],
    from_path: &str,
    to_fields: &'static [phoxal::port::NamedPort],
    to_path: &str,
    connection: &str,
) -> u128 {
    let (from, from_revision) = phoxal::port::endpoint_contract(from_fields, from_path)
        .expect("source must name a leaf port");
    let (to, to_revision) = phoxal::port::endpoint_contract(to_fields, to_path)
        .expect("destination must name a leaf port");
    assert!(
        from.payload.wire_matches(&to.payload),
        "incompatible wire schemas; use a Behavior to transform the payload"
    );
    Revision::START
        .text("phoxal connection v1")
        .text(connection)
        .byte(from.kind as u8)
        .text(from_path)
        .include(from_revision)
        .schema(&from.payload)
        .text(to_path)
        .include(to_revision)
        .schema(&to.payload)
        .finish()
}
