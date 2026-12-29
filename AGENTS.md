# Working on Phoxal Studio

## Start with the person teaching the robot

User experience comes first.
Someone should be able to assemble a robot, give it a purpose, demonstrate or correct an action, and find out whether it can do the job independently in changed conditions.
Make that journey possible without requiring the person to write code, import a model, or understand the neural network.
Give people a clear next action, show what the robot perceived and did, and make it easy to recover when something goes wrong.

For example, after a demonstration, the teacher should be able to move the target, let the robot try again unaided, and review the moment it went wrong.
They should be able to correct that moment without repeating unrelated setup.

## Choose what serves the goal

Start each change by identifying the task and the observable result that would make it easier or more reliable.
Keep, improve, replace, or remove any part of Studio on that basis.
Never keep an implementation simply because it already exists.
Weigh alternatives by usability, correctness, simplicity, and long-term maintainability.
Give little weight to past investment or the effort of replacing a poor fit.
The [README](README.md) describes the current build.
Its navigation, file layout, geometry tools and source integration do not define the next design.
When intentionally changing behavior, update the affected tests and documentation and verify the replacement through the user's workflow.
Run verification locally using [the Studio checks](README.md#verify-changes).
Protect user work and robot histories, and require explicit authorization to operate hardware.

Keep physical prototyping simple enough to try an idea immediately.
Support direct joints between bodies and remove the separate mounting-point concept.
Let people combine basic shapes and real device models or bring in meshes from external tools.
Make the physical effects of a change visible in simulation.

People and agents should be able to teach and evaluate through the same Rust operations.
The robot should learn how to coordinate its own components from the commands and observations available on its hardware.
Treat programmed skills such as differential drive and computed odometry as temporary comparison cases.
Keep device limits, safety controls and real sensor readings independent of learned behavior.
Make it possible to operate the components directly without the brain, with only one active command source at a time.
Keep each robot's learned state and history under its owner's control, separate from the reusable Brain implementation.
Distinguish assisted practice from unaided tests and simulated results from physical operation.

## Review every part of the experience

Review the whole affected journey in the running native application, including elements carried over unchanged.
Before calling the redesign finished, cover every user-visible surface and interaction, including infrequent paths.

- Walk through first use, ordinary work, and return visits.
  Check whether someone can tell what to do, what changed, what was saved, and how to undo or recover.
- Inspect every view, panel, menu, modal dialog, button, field, icon, tooltip, message, shortcut hint, and piece of viewport feedback in context.
  Ask what each element helps the user do and whether the task would be clearer without it.
  Remove redundant choices and steps, simplify language, and keep essential instructions visible without hovering.
- Exercise relevant states including hover, focus, selection, disabled controls, empty content, progress, cancellation, errors, retries, and success.
  Check pointer and keyboard use, focus after closing a dialog, and preservation of unfinished work.
- Check spacing, alignment, typography, contrast, hit areas, clipping, and resizing at pixel level.
  Use realistic content, long names, and both normal and compact windows, including 1280 × 720 effective pixels.
  Prefer 4K at 60 Hz for detailed review when available.
- Fix issues and repeat the workflow.
  Automated checks and screenshots support hands-on review.
  Report what you exercised, the build and display conditions, and any unreviewed paths or remaining problems.

## Distinguish testing from completion

Early iterations may expose only enough working behavior to test an idea.
Make their temporary status clear in the build being evaluated and in the handoff.
Explain what someone can try, what is provisional or simulated, and what still needs implementation or review.
Describe an experience as finished only after it works end to end, every visible detail has been reviewed and refined, and the revised workflow has been verified in the app.
