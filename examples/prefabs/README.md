# prefab toolbox

Prefab toolbox for Live for Speed layout editing via InSim.

Features:

- Spawn prefabs directly onto your Shift+U cursor as a movable/rotatable clipboard ghost (no pre-selected object required; uses selection anchor, last `O` cursor position, or ground in front of the camera via `GetZ`).
- Save the current multi-object selection to YAML as a new prefab.
- Reload prefab definitions from disk.
- Paint ad-hoc text using painted letter objects or letterboard signs (`LetterboardWY` / `LetterboardRB`) without needing a pre-selected anchor.
- Distribute objects evenly along a spline (read: curve) defined by the current selection.
- Build concrete ramps from selected guide objects.
- Build and rebuild linear arrays (straight line / staircase / stack) and radial arrays, jiggle / reverse-jiggle selections, nudge X/Y/Z + Drop to Ground (`GetZ`) + Level Z, and orbit/rotate Top Down and Side View cameras by 90°.

## Usage

- Standalone: run the compiled binary directly (defaults to `--addr 127.0.0.1:29999 --prefabs ./prefabs`).
- `cargo run -- --help`
- Example: `cargo run -- --addr 127.0.0.1:29999 --prefabs ./prefabs`
- Build standalone binary: `cargo build --release`

### Toolbox

- The UI uses a 3-tab sidebar (`Build` | `Edit` | `View`) with a `Sel | Undo | H` header (`H` collapses the entire menu to a single square button).
- **Build**: `Prefabs` dialog (centred on the anchor in XY, searchable, auto-closes on pick), `Save Selection`, `Paint Text`, `Signs Text`, plus `Linear` array, `Radial` array, `Spline` distribution (all with Rebuild), `Ramp` (Grade / Bank), and `Grid` (Start Grid / Pit / Pit Box).
- **Edit**: `Rotate`, `Rotate Each`, `Parallel Copy`, `Mirror X/Y`, `Jiggle` / `Rev Jiggle`, `Flip 180°`, `Match Hdg`, `Snap (deg)`, `Straighten`, `Replace w/ 1st`, and the Nudge pad (`N/S/E/W`, `Up/Down Z`, `Drop Ground`, `Level Z`).
- **View**: `Top Down`, `Side View`, `+90°` camera rotation, plus `Compass` and `Selected Objects` toggles.

## Prefab YAML schema

```yaml
- name: "my-prefab"
  objects:
    - !Control
      xyz:
        x: -9556
        y: -30695
        z: 8
      kind: Start
      heading:
        radians: 0.0
      floating: false
```

`objects` entries are direct serde representations of `ObjectInfo`. The x,y,z
coordinates should be relative to each other.
