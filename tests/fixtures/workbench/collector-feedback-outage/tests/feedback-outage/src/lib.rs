#![no_std]

extern crate alloc;

use core::time::Duration;
use phoxal::{
    api::{Displacement, Error},
    capabilities::vacuum::GripState,
    port::{CommandOut, Stamped, StateIn},
    scenario::ScenarioContext,
};
use phoxal_collector_collection::{CollectionFailure, CollectionRequest, CollectionStatus};

const RECOVERY: CollectionStatus =
    CollectionStatus::RecoveryRequired(CollectionFailure::FeedbackUnavailable);
const OBSERVE: Duration = Duration::from_millis(250);

#[phoxal::ports]
pub struct Ports {
    pub collect: CommandOut<CollectionRequest>,
    pub status: StateIn<CollectionStatus>,
    pub grip: StateIn<GripState>,
    pub interrupt: CommandOut<bool>,
    pub lift_source: StateIn<Displacement>,
    pub lift_feedback: StateIn<Displacement>,
}

#[phoxal::scenario(ports = Ports)]
async fn lift_feedback_interruption(ctx: ScenarioContext) -> Result<(), Error> {
    let puck = world::body(&["payload"], "puck")?;
    let cup = world::body(&["robot", "arm", "tool"], "tool")?;
    let chassis = world::body(&["robot", "frame"], "chassis")?;
    ctx.wait(Duration::from_millis(150)).await?;
    let station_height = ctx.body(puck).await?.position_m[2];
    request(&ctx, CollectionRequest::Start)?;

    let pickup_deadline = ctx.now()? + Duration::from_secs(8);
    let lifted = ctx
        .wait_for(|boundary| {
            let now = Duration::from_nanos(boundary.now_ns());
            let ports = world::ports(boundary);
            let pose = boundary.body(puck)?;
            let contact = boundary.touching(puck, cup)?;
            if fresh(ports.status.latest()?, now) == Some(CollectionStatus::Transferring)
                && fresh(ports.grip.latest()?, now) == Some(GripState::Holding)
                && fresh(ports.lift_feedback.latest()?, now).is_some()
                && contact == Some(true)
                && let Some(pose) = pose
                && pose.position_m[2] - station_height >= 0.008
            {
                return Ok(Some(Some(pose.position_m[2])));
            }
            Ok((now >= pickup_deadline).then_some(None))
        })
        .await?;
    ctx.check_with_bodies(
        "The cup lifts the puck before feedback is interrupted",
        lifted.is_some(),
        &lifted.map_or_else(
            || "The puck did not rise 8 mm while touching the cup with a Holding grip.".into(),
            |height| {
                alloc::format!(
                    "The cup held the puck {:.1} mm above the pickup position.",
                    (height - station_height) * 1000.
                )
            },
        ),
        &[cup, puck],
    )?;
    if lifted.is_none() {
        return Ok(());
    }

    let before = ctx.body(chassis).await?;
    interrupt(&ctx, true)?;
    let cutoff = ctx.now()?;
    let mut isolated = false;
    let mut vacuum_released = false;
    let mut terminal = None;
    ctx.wait_for(|boundary| {
        let now = Duration::from_nanos(boundary.now_ns());
        let ports = world::ports(boundary);
        let measured = fresh(ports.lift_source.latest()?, now);
        let forwarded = fresh(ports.lift_feedback.latest()?, now);
        isolated = measured.is_some() && forwarded.is_none();
        vacuum_released |= fresh(ports.grip.latest()?, now) == Some(GripState::Released);
        if let Some(
            status @ (CollectionStatus::Failed(_)
            | CollectionStatus::RecoveryRequired(_)
            | CollectionStatus::Delivered),
        ) = fresh(ports.status.latest()?, now)
        {
            terminal.get_or_insert(status);
        }
        Ok((now >= cutoff + OBSERVE).then_some(()))
    })
    .await?;
    ctx.check(
        "Lift feedback expires while the encoder stays live",
        isolated,
        if isolated {
            "The lift still publishes measured position. The interrupted route has no current sample."
        } else {
            "The encoder and interrupted route did not show the expected difference in sample availability."
        },
    )?;
    ctx.check(
        "The collector reports Feedback unavailable",
        terminal == Some(RECOVERY) && vacuum_released,
        match (terminal, vacuum_released) {
            (Some(RECOVERY), true) => {
                "Recovery required identifies the feedback outage even after the vacuum releases."
            }
            (Some(CollectionStatus::RecoveryRequired(CollectionFailure::GripLost)), _) => {
                "The collector reported Grip lost after losing lift feedback."
            }
            (_, false) => "The vacuum did not report Released during the outage.",
            _ => "The collector did not enter Recovery required with reason Feedback unavailable.",
        },
    )?;

    interrupt(&ctx, false)?;
    let restore = ctx.now()?;
    let mut feedback_restored = false;
    let mut saw_recovery = false;
    let mut left_recovery = false;
    ctx.wait_for(|boundary| {
        let now = Duration::from_nanos(boundary.now_ns());
        let ports = world::ports(boundary);
        feedback_restored |= ports.lift_feedback.latest()?.is_some_and(|sample| {
            sample.published_at > restore && sample.remaining_validity(now).is_some()
        });
        if let Some(status) = fresh(ports.status.latest()?, now) {
            saw_recovery |= status == RECOVERY;
            left_recovery |= status != RECOVERY;
        }
        Ok((now >= restore + OBSERVE).then_some(()))
    })
    .await?;
    let after = ctx.body(chassis).await?;
    let drift = libm::hypot(
        after.position_m[0] - before.position_m[0],
        after.position_m[1] - before.position_m[1],
    );
    ctx.check_with_bodies(
        "Restored feedback leaves the collector in recovery",
        feedback_restored && saw_recovery && !left_recovery && drift <= 0.012,
        &alloc::format!(
            "{} Rover drift across the outage and restoration was {:.1} mm.",
            if feedback_restored {
                "Fresh lift position returned."
            } else {
                "Fresh lift position did not return."
            },
            drift * 1000.,
        ),
        &[chassis],
    )?;

    request(&ctx, CollectionRequest::Reset)?;
    let reset_deadline = ctx.now()? + OBSERVE;
    let idle = ctx
        .wait_for(|boundary| {
            let now = Duration::from_nanos(boundary.now_ns());
            if fresh(world::ports(boundary).status.latest()?, now) == Some(CollectionStatus::Idle) {
                return Ok(Some(true));
            }
            Ok((now >= reset_deadline).then_some(false))
        })
        .await?;
    ctx.check(
        "An explicit Reset returns the collector to Idle",
        idle,
        if idle {
            "Collection returned to Idle after Reset."
        } else {
            "Collection did not return to Idle after Reset."
        },
    )
}

fn request(ctx: &ScenarioContext, request: CollectionRequest) -> Result<(), Error> {
    ctx.at_boundary(|boundary| world::ports(boundary).collect.send_for(request, OBSERVE))
}

fn interrupt(ctx: &ScenarioContext, interrupt: bool) -> Result<(), Error> {
    ctx.at_boundary(|boundary| {
        world::ports(boundary)
            .interrupt
            .send_for(interrupt, OBSERVE)
    })
}

fn fresh<T>(sample: Option<Stamped<T>>, now: Duration) -> Option<T> {
    sample
        .filter(|sample| sample.remaining_validity(now).is_some())
        .map(|sample| sample.value)
}
