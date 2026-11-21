# Yellowhammer architecture and roadmap

## How a map flows through the system

```
Wizard choices ──► wizard::generate ──► MapDocument ◄──► editor (Bevy/egui)
                                           │   ▲
                                           │   └── project::load / save (.yhmap)
                                           ├──► validate::validate  (plain-language issues)
                                           └──► export::to_vmf ──► .vmf
                                                                  │
                         yellowhammer-compile:  VBSP ─► VVIS ─► VRAD ─► .bsp ─► tf/maps ─► launch TF2
                                            (Wine on Linux, native on Windows)
```

### MapDocument (crates/yellowhammer-core/src/document.rs)

A flat list of `MapObject`s plus `MapSettings`. Each object has a name, an outliner
group, a lock flag and a `Transform` (origin, pitch/yaw/roll, uniform scale), plus one of:

* **Brush**: a `Shape` (Block, Ramp, Stairs, Cylinder) with per-face materials. It can
  optionally be a brush entity (`func_detail`, `func_respawnroom`, `trigger_capture_area`
  and others) with keyvalues and outputs.
* **Prop**: a model path. It exports as `prop_static`, or as `prop_dynamic` when it has a
  name or a scale other than 1.
* **Entity**: a point entity with a classname, keyvalues and I/O outputs.

All geometry uses Source conventions: Z up, Hammer units, Source `QAngle` maths
(`geom::Angles::matrix` matches `AngleMatrix`). The editor converts to Bevy's
Y-up frame only when it renders.

### Shapes and VMF planes

Shapes build convex polyhedra in local space with the origin at the bottom centre.
Faces are stored counter-clockwise when seen from outside. VMF wants three plane
points clockwise from outside, so export walks each face backwards. A unit test checks
every emitted plane against Hammer's own winding for a reference cube.

### Floor plans (footprint.rs)

* A **footprint** is an outline polygon plus optional convex solid holes, in Source X/Y
  units, stored in the map settings. Shapes (rectangle, cross, T, U, H, A, hourglass,
  octagon, hexagon, Z, or drawn by the user) are defined in a normalized -1..1 square
  and scaled to the chosen size.
* **Symmetry**: mirrored across X = 0 (most shapes, and mirrored drawings, which store
  only the left half), turned 180 degrees (Z) or free (unsymmetrical drawings).
* **Size limits**: Source's world is +-16384 units and VBSP fails near the edge, so
  sizes are clamped to 31680 x 31680 x 15808 (512-unit margin), on a 64-unit grid.
* **Planner**: finds the biggest spawn room (1024 x 768 down to 512 x 512) that fits
  near RED's end facing east, north or south, preferring the westernmost spot and a door
  with the longest clear view. BLU gets the mirrored or turned room, or a separate search
  for free shapes. The objective goes on the centre line (or at the centre for turned
  shapes) at the most open spot nearest the middle between the doors.
* `convex_pieces` splits an outline into convex brushes (vertical strips, then merged).

### Generated starting map (wizard.rs)

* **Sealed hull** (locked). The floor follows the outline (one object made of convex
  pieces, dev texture on top) over a hidden nodraw slab. Walls stand outside every
  edge, are lengthened at outward corners so neighbours overlap, reach below the floor,
  and use dev textures up to 512 units with skybox above. Holes are solid columns. The
  ceiling is skybox. Because the hull is always sealed, the generated map can't leak.
* **Spawn rooms** where the planner put them (RED west, BLU east), built in the room's
  own frame so they can face any of the four directions. Each has walls, a ceiling,
  a doorway, a `func_respawnroom`, a `func_respawnroomvisualizer` (no-entry barrier for
  the enemy team), N `info_player_teamspawn` facing the middle, an optional resupply
  locker (`prop_dynamic` + `func_regenerate`) and an `env_cubemap`.
* **Layout**: open arena (mirrored cover), three lanes (dividers with connectors) or
  central hill (platform plus four ramps; the hill shrinks on small maps).
* **KOTH**: cap point base prop, `team_control_point`, `trigger_capture_area`
  (outputs: prop skin plus `SetRed/BlueKothClockActive` on `tf_gamerules`),
  `team_control_point_master`, `tf_logic_koth`, `tf_gamerules` and a `logic_auto`
  (goal strings, respawn wave times).
* **CTF**: per team, an `item_teamflag` and a `func_capturezone`, placed 60% of the way
  from the objective to the spawn door (or the nearest spot where the zone fits).
* **CP and payload** (objectives.rs) follow a *route*: RED's door → the objective →
  BLU's door, straight where it can be, otherwise a shortest path on a 64-unit grid
  (8-way A*, then string-pulled) that stays 64 units inside the outline and off the spawn
  rooms. Near the middle the route runs along X so a track climbs the hill by its ramps.
  `floor_at` reads the walkable height (tops of unlocked solid brushes) so points and track
  nodes sit on the hill, ramps and platforms.
  * **Symmetric CP**: N points spread over 10–90% of the route, the one nearest the
    middle snapped onto it. RED owns the west half, BLU the east, the middle is neutral;
    `team_previouspoint_2_0` / `_3_0` chain them. `team_round_timer` → master `SetWinner 0`
    (stalemate) when it runs out.
  * **Attack/defend**: all points RED-owned, RED can't cap (`team_cancap_2` 0), BLU's
    order via `team_previouspoint_3_0`, master `cpm_restrict_team_cap_win` 2.
    `team_round_timer` with setup → `func_door` setup gate on BLU's door, `OnFinished` →
    `game_round_win` (RED); captures `AddTime`.
  * **Payload**: `path_track` chain (sampled every 32 units along the route, kept at
    corners, slope changes and checkpoints), `func_tracktrain` (clip brush, origin written
    from the object), bomb cart `prop_dynamic`, push zone `trigger_capture_area`
    (`OnNumCappersChanged` → `team_train_watcher.SetNumTrainCappers`, cap time 99999),
    `dispenser_touch_trigger` + `mapobj_cart_dispenser`, all parented to the train and
    locked together. Checkpoint nodes' `OnPass`: `CaptureCurrentCP`, `SetOwner 3`, then
    `SetControlPoint` to the next point and `AddTeamTime`; the last stops the cart and
    fires the explosion. The watcher handles movement and links nodes to points.
  * Point counts are capped to what fits (448 units apart along the route).
  * Keyvalue names were checked against TF2's own `bin/tf.fgd` and `base.fgd`.
* Layout pieces and the intro camera are only placed where they fit inside the outline
  and clear of the spawn rooms (and, for CP/payload, off the points and the track).
* **Lighting**: `light_environment` and `shadow_control` from a preset that matches the sky.

### Validation (validate.rs)

Plain-language errors and warnings:

* entities outside the sealed area (which cause leaks)
* spawns or items buried in brushes
* missing or too few spawns, and spawns outside their respawn room
* unlinked respawn visualizers and capture areas
* missing mode entities
* map name prefix not matching the mode
* light count problems
* degenerate brushes

Every generated combination of mode × size × layout is tested to produce zero issues.

### Assets (assets.rs, vpk.rs, vtf.rs)

* TF2 is found through Steam's `libraryfolders.vdf`. Native, Flatpak and Snap Steam
  installs are checked on Linux, and Program Files on Windows.
* The stock VPKs (`tf2_misc`, `tf2_textures`, `hl2_misc`, `hl2_textures`) are read
  with a small built-in VPK reader. It lists every `models/props*/…mdl`, the world
  materials and the skyboxes, so the explorer only offers assets the player really has.
* User assets live in `tf/custom/yellowhammer_assets/`, which the game and the compilers
  mount automatically. Images are converted to VTF 7.2 (BGRA8888 with a full mip chain)
  plus a `LightmappedGeneric` VMT.

### Assets and previews (crates/yellowhammer-assets)

* `GameFs` reads a game path from, in order: the user's assets folder,
  `tf/custom/*`, loose `tf/` and `hl2/` files, then the VPKs.
* Materials: VMT parsed with the KeyValues reader (`patch` materials resolved);
  `$basetexture`, `$alphatest`, `$translucent`, `$nocull`, `%compilenodraw` used.
* Textures: decoded with the `vtf` crate (DXT1/3/5 and the common uncompressed
  formats), downscaled to 256 px for icons and 512 px (mipmapped, repeating,
  8x anisotropic) for the viewport.
* Models: `vmdl` reads MDL/VVD/VTX; only the default option of each body group is
  used; materials are resolved through `$cdmaterials`.
* Thumbnails come from a small software rasterizer (depth buffer, 2x
  supersampling, alpha-tested foliage) on worker threads, cached as PNGs.
* Brush texture coordinates come from `export::face_uv`, the same world-aligned
  axes and 0.25 scale written to the VMF, so the viewport matches the game.

### Compile (crates/yellowhammer-compile)

* Finds the compilers in this order: `YELLOWHAMMER_TOOLS_DIR`, then `bin/x64`,
  `binwin/x64`, `bin` and `binwin`. It prefers stock tools in a folder that has the
  engine DLLs, then the `++` builds.
* On Linux each tool runs as `wine <tool.exe> … -game Z:\…\tf Z:\…\map`, with
  `WINEDEBUG=-all`. Output streams line by line to the editor's log.
* `leaked` in the VBSP output is reported as a leak with an explanation.
* The BSP is copied to `tf/maps` and TF2 is launched with
  `steam -applaunch 440 -novid +sv_cheats 1 +map <name>`.

### Editor (app/)

* `state.rs`: the `Editor` resource (document, selection, snapshot undo/redo, issues),
  the `Library` (install + assets), `UiState` and the background `CompileJob`.
* `scene.rs`: builds one Bevy mesh per object, coloured per material (vertex colours),
  hides skybox and nodraw faces so you can see in from above, draws triggers
  translucent and props and entities as sized placeholders. Each object's mesh is rebuilt
  only when that object is touched. Transforms are synced every frame.
* `picking.rs`: exact ray casts against brush solids (per face, skipping invisible
  tool faces) and prop triangles, ignoring anything the camera is inside. Separate
  "select" and "surface" queries; the surface query reports the face role for
  one-face painting.
* `viewport.rs`: fly camera, drag to move, Shift+drag for height, Ctrl+drag to resize
  or scale, Q/E to rotate, drop placement (push out of walls, settle on floors),
  material painting, drop previews and grid overlay.
* `preview.rs`: live camera preview. A second Bevy camera renders the selected (or
  dragged-in) `info_observer_point` into a texture shown by egui. Editor-only things
  (gizmos, trigger zones, tool brushes, entity markers) sit on render layer 1, which
  that camera doesn't see. The main 3D camera renders into the space between the
  panels; egui has its own full-window camera.
* `ui.rs`: welcome screen, the 6-step wizard, toolbar, asset explorer with drag
  sources, inspector (transform, size, material, detail toggle, team, keyvalues,
  outputs), map settings (sky and lighting), outliner, problems panel, and the compile,
  open, settings and help windows.
* `import.rs`: desktop file drops become custom assets.

## Known limitations of this first version

* No lightmaps, shadows or skybox in the viewport yet (flat sun + ambient light).
* Animated, translucent-sorted and multi-skin props show their default skin only.
* Brush rotation in the viewport is yaw-only. Non-90° yaw is allowed, but VBSP prefers
  axis-aligned brushes, so keep large structural walls at 0/90/180/270.
* Custom assets aren't packed into the BSP yet, so other players won't see them
  until packing lands. Local testing works.
* The editor code targets Bevy 0.16 and bevy_egui 0.36. Upgrading to newer Bevy is a
  mechanical port, mostly renamed APIs.

## Roadmap

1. **Nicer visuals.** Skybox preview, a lighting preview, per-face texture
   alignment controls and a skin picker for props.
2. **Better manipulation.** On-screen translate/rotate/scale handles, multi-select,
   box select, per-face material painting, texture alignment, copy/paste and prefabs
   (doors, health packs with spawn rooms, sniper decks).
3. **Shipping maps.** Pack custom assets into the BSP (bspzip) and generate
   `.nav` (`nav_generate`). Support cubemap building, a release checklist and a
   workshop/tf2maps.net export.
4. **More objective variety.** Multi-stage attack/defend and payload
   (`team_control_point_round`), forward spawns that move up as points fall, payload
   race (`tf_logic_multiple_escort`), rollback zones and branching tracks.
5. **Track tools.** Drawing a track by clicking, curved sections, and elevators.
6. **Bring your own models.** Convert OBJ/glTF to SMD/QC and compile with studiomdl
   (through Wine on Linux), with collision generated from the mesh's convex hull.
7. **Other Source games.** Move the TF2-specific catalog and generators behind a
   `Game` trait (entity names, FGD data, asset roots, compilers) and add game packs.
