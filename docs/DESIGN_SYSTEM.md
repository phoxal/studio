# Studio design system

The approved foundation is neutral industrial engineering, operating-system theme by default, compact desktop density, one neutral palette across workspaces, and inline property editing with Undo.
The shared interaction patterns apply across Design, Develop and Test.
See the [Workbench guide](WORKBENCH.md) for workflow and qualification context.

## Theme and surfaces

Centralize semantic colors, typography, spacing, control dimensions, radii, and elevation.
Support light and dark themes and resolve the initial preference from the operating system.
The workbench, native dialogs and detached tool windows use the same current operating-system preference and share the palette for that appearance.
Use light as the initial design reference.
Use slightly cool neutral surfaces and a blue interaction accent as design starting points.
Workspace identity comes from the visible workspace label, tools, content and layout.
Use color and text together to distinguish selection, focus, validation, warnings, errors, simulation and physical execution.
Use `#191C22` for dark shell chrome, `#22262E` for docked panels and primary work surfaces, `#2B3039` for raised controls and inputs, and `#373F4B` for dividers.
Selection uses `#263A58` and focus and active navigation use `#80ACFF`.
Light appearance uses a cool shell, pale docked panels, white work surfaces and a darker blue interaction accent.
Keep toolbar actions flat at rest and reserve the filled accent for the principal action.
Check exact palette values and contrast on representative controls in both themes.

Use flush, contiguous docked panels with shared dividers.
A splitter has a narrow visible line and a larger drag target.
Use flat section headers and compact aligned controls.
Reserve elevation for popovers, menus and dialogs.
Use native window decorations.
The Activity rail uses an isometric cube for Design, connected nodes for Develop and a flask for Test.
Each 64 px item has a 20 px icon and 12 px label, with a 44 px leading indicator for the current workspace and an independent keyboard focus ring.
Inactive items sit directly on the continuous 76 px rail.
One consistent outlined icon family can include domain-specific joint, sensor and actuator icons.
Recognizable common actions may use icon buttons with tooltips.
Primary workflows and critical actions need readable text.
Use short functional motion where it aids interaction and respect reduced-motion preferences.

## Typography and layout

Use the native system UI typeface and tabular numerals for changing measurements.
Use monospace for source, logs and technical identifiers.
All dimensions are logical pixels.

| Text role | Size | Weight |
| --- | ---: | ---: |
| Workspace heading | 18 | 600 |
| Panel heading | 14 | 600 |
| Section heading | 13 | 600 |
| Standard UI text | 13 | 400 |
| Supporting information | 12 | 400 |
| Code and technical identifiers | 12 | 400 |

| Element | Baseline |
| --- | ---: |
| Fine alignment | 2 px |
| Base spacing | 4 px |
| Related controls | 8 px |
| Panel content padding | 12 px |
| Section separation | 16 px |
| Major separation | 24 px |
| Standard control or table row | 28 px |
| Tree row | 26 px |
| Panel header | 32 px |
| Standard icon | 16 px |
| Toolbar icon | 20 px |
| CAD tool icon | 18 px |
| Control radius | 4 px |
| Dialog radius | 8 px |
| Divider | 1 px |

## Controls and editing

Use shared buttons, inputs, tree rows, panel headings, menus and tooltips.
Represent hover, press, selection, active tool, keyboard focus, disabled, read-only, invalid and busy states consistently.
Selection, keyboard focus and active tool are independent states.
Show an actionable reason for an unavailable command.
Maintain selection across the browser, viewport and Inspector.
Use common keyboard navigation and visible focus in both themes.

Engineering quantities support direct entry, explicit units and appropriate precision.
Show editable, derived, bound, unavailable, invalid and mixed states consistently.
Keep derived values read-only and identify their source.
Use supported expressions and named parameters for CAD dimensions, and keep program settings within their authored Rust contracts.
Offer reset to a meaningful default where applicable.
Keep the entered draft and show an error beside an invalid field while retaining its last committed value.
Enter, Tab or leaving the field commits a valid draft, and Escape discards an uncommitted draft.
Use a valid commit or controlled preview for expensive CAD regeneration, with an explicit diagnostic if a downstream feature fails.
Sliders suit live interactive controls such as moving a simulated joint.

Commit valid property edits to the authored model inline, with one Undo transaction per user action.
A gizmo drag previews continuously and creates one Undo entry when committed.
Project persistence is a distinct operation governed by the Project workflow.
Use contextual panels for multi-step operations that need access to the viewport or graph, and commit the reviewed task in one transaction.
Use a modal for an independent operation such as Project creation, a named release or conflict resolution.
Keep one ordinary application modal active and allow a native file picker to return to its invoking task.
Popovers offer options and contextual actions, and tooltips provide information.
Authored configuration, simulated interaction and physical control each have explicit contexts.
Editing a property never actuates hardware.

## Menus and feedback

Group contextual menu items by viewing, editing and removal, while keeping essential actions discoverable in the normal command surface.
Use 28 px menu rows, a 200 px minimum width, 16 px icons, 4 px internal padding, and right-aligned shortcut hints.
Keep menus within the window and support pointer and keyboard navigation.
Right-click selects an unselected object and preserves the existing multi-selection when opened on one of its members.

Use inline feedback for invalid fields, the Status Bar for ordinary activity, and progress for operations such as Build and import.
Show determinate progress only when the subsystem can report it.
Keep unresolved issues visible, and distinguish current problems from logs and earlier build or Run output.
Use a non-blocking notification for significant completion and a modal for a decision that needs immediate resolution.
Execution feedback presents actual state with text and color, and physical faults stay visible until resolved or acknowledged.
If cancelling takes time, show **Cancellation requested** until the underlying operation confirms **Cancelled**.

## Viewport

Use soft engineering lighting, a low-contrast neutral background, and a scale-aware grid.
When a Scene or Scenario has a default ground plane, tint its viewport surface with the active presentation palette and keep contact shadows visible.
Use the captured world's ground setting and lighting when reviewing a Run or Scenario result.
Preserve authored appearance under both UI themes.
Use visible selection outlines, subtle hover preselection and available object edges.
Use conventional red X, green Y and blue Z axes consistently in the orientation indicator and transform tools.
Keep camera and display modes, grid, and overlay settings with the view.
Inspect readability, geometry contrast, focus, pointer targets and layout in representative native workspaces during UI qualification.
