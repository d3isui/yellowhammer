<p align="center"><img src="assets/brand/png/logo.png" alt="Yellowhammer" width="560"></p>

# Yellowhammer

Named after Alabama's state bird, the yellowhammer (yellow-shafted flicker), a woodpecker,
which seemed right for something that hammers out maps.

A guided, drag-and-drop map maker for **Team Fortress 2**, built for people who
find Hammer heavy. It works on Linux first (Arch/CachyOS tested paths) and on Windows.

1. **Guided start.** Pick a game mode, size, map shape, sky, lighting and
   spawn settings. Yellowhammer builds a sealed, playable starting map with spawn
   rooms, doors, resupply, the objective, and lighting already set up.
2. **Drag and drop.** Drag rooms, corridors, doors, shapes, gameplay items (health,
   ammo, spawns, lights) and TF2 props from the library onto the map. Then move, turn
   and resize them with the handles on the object itself.
3. **Buildings and tunnels, not just flat ground.** Rooms are hollow and light
   themselves. Doors, windows, pits and tunnels are *cut-outs*: put one in a wall, a
   hill or the ground and it cuts an opening there.
4. **Plain-language checks.** Problems like leaks, missing spawns or unlinked capture zones
   are explained before you compile.
5. **One-click Compile & Play.** Runs VBSP/VVIS/VRAD (through Wine on Linux),
   copies the map into `tf/maps` and launches TF2 on it.

<p align="center"><img src="docs/images/editor.png" alt="The editor with the cutaway on: two rooms with doors and a window, a pit and an underground tunnel" width="900"></p>

Game modes: **King of the Hill**, **Capture the Flag**, **Control Points** (symmetric
3CP/5CP and attack/defend) and **Payload**.

## Download

Get the latest build from the [Releases page](../../releases/latest). You need Team
Fortress 2 installed through Steam.

* **Linux** (`yellowhammer-linux-x86_64.tar.gz`): extract it and run `./yellowhammer`, or run
  `scripts/install-desktop.sh` inside the folder to add it to your app launcher. Compiling
  maps needs Wine (`sudo pacman -S wine` on Arch, `sudo apt install wine` on Debian/Ubuntu).
* **Windows** (`yellowhammer-windows-x86_64.zip`): extract it and run `yellowhammer.exe`.
  The builds aren't code-signed, so SmartScreen may ask you to confirm the first time
  (More info → Run anyway).

`yellowhammer-cli` in the same download is the command-line version (see below).

## Layout

```
crates/vmf               KeyValues (VMF/VMT/VDF) reader + writer, no deps
crates/yellowhammer-core     map model, shapes, cut-outs (carve), ground, map
                         generator, validator, VMF export, project files,
                         TF2/VPK discovery, VTF writer
crates/yellowhammer-compile  compiler discovery, Wine wrapping, compile pipeline, launch
crates/yellowhammer-assets   reads TF2 materials (VMT), textures (VTF) and models (MDL)
                         from loose files and VPKs; renders explorer thumbnails
crates/yellowhammer-cli      `yellowhammer` command-line tool (same features, no GUI)
app                      `yellowhammer`: Bevy 0.16 + bevy_egui 0.36 GUI
```

Only `app` depends on Bevy, so the core can be tested and scripted without a GPU.

## Building on Arch / CachyOS

```sh
sudo pacman -S --needed rustup base-devel pkgconf alsa-lib systemd-libs \
    vulkan-icd-loader libxkbcommon wayland wine
rustup default stable

cargo test --workspace --exclude yellowhammer   # core tests
cargo run --release -p yellowhammer              # the editor
cargo run --release -p yellowhammer -- ~/Documents/Yellowhammer/koth_x/koth_x.yhmap  # open a project
cargo run --release -p yellowhammer-cli -- doctor       # check TF2 / compilers / Wine
```

`cargo editor` and `cargo yh <args>` are shortcuts for the last two (set in `.cargo/config.toml`).

The first editor build takes a few minutes because of Bevy. `Cargo.lock` pins the exact
dependency versions the editor was built and tested with (Bevy 0.16.1, bevy_egui 0.36.0, egui 0.32).

## Building on Windows

Install Rust from rustup.rs (MSVC toolchain), then run the same `cargo` commands.
Wine isn't needed; the compilers run natively.

## Map compilers on Linux

TF2's Linux build doesn't include `vbsp`/`vvis`/`vrad`, so Yellowhammer runs the
Windows ones through Wine. It looks in this order:

1. `$YELLOWHAMMER_TOOLS_DIR` (a folder with `vbsp.exe`, `vvis.exe`, `vrad.exe`, or the `++` versions)
2. `Team Fortress 2/bin/x64` and `Team Fortress 2/binwin/x64`, then `bin` and `binwin`

It prefers Valve's stock tools in a folder that also has the engine DLLs
(`tier0.dll` and others), then the community VBSP++/VVIS++/VRAD++ builds. If you keep a copy
of TF2's Windows `bin` folder in `binwin/`, that's picked up automatically.

The tools find their DLLs and the game's `hl2/`, `platform/` and `tf/` folders by
assuming they sit in `<root>/bin/x64`. When they live somewhere else (like `binwin/x64`),
Yellowhammer builds a mirror of symlinks in `~/.local/share/yellowhammer/wine-root`
(`bin/x64 -> binwin/x64`, `tf -> .../tf` and so on) and runs them from there. Your
TF2 install isn't changed.

Other overrides:

| Variable | Purpose |
|---|---|
| `YELLOWHAMMER_TF2_DIR` | the `Team Fortress 2` folder, if auto-detection misses it |
| `YELLOWHAMMER_WINE` | a specific `wine` binary (e.g. a Proton or CachyOS Wine build) |
| `YELLOWHAMMER_TOOLS_DIR` | a custom compiler folder |

## Command line

```sh
yellowhammer-cli new meadow --mode koth --size medium --layout hill --sky sky_well_01
yellowhammer-cli new quarry --ground deep   # flat, shallow, medium (default) or deep
yellowhammer-cli validate koth_meadow.yhmap
yellowhammer-cli compile koth_meadow.yhmap --fast --run
yellowhammer-cli skies     # which sky names exist in your install
yellowhammer-cli doctor    # what's found / missing
```

## Asset explorer

Every shape, gameplay item, prop and material is shown as an icon rendered from
the real TF2 content: models with their textures, materials as swatches. Switch
between **Icons** and **List**, resize icons with the slider, and hover any entry
for a large preview. Icons render in the background and are cached in
`~/.local/share/yellowhammer/thumbs` (Settings → *Clear thumbnail cache* to redo them).
Breakable gibs and 3D-skybox copies are hidden unless you tick *Show gibs and
skybox props*.

The viewport draws brushes with their actual textures, aligned exactly as they
will be in game, and props and pickups (health kits, ammo, intelligence) with
their real models. Use **3D view** (V) for an angled overview and **Focus** (F)
to frame the selection.

Drops land where you point, even inside rooms: the item goes on the surface under
the cursor, is pushed out of walls and settles onto the floor. Trigger volumes
(respawn rooms, capture zones) never catch drops. Untick **Zones** (H) to hide
them, and click the same spot again to cycle through overlapping objects.

**Painting.** Drag a material onto any shape, including the locked floor and outer
walls, to retexture its visible faces (nodraw undersides and the sky stay as they
are). Hold **Shift** while releasing to paint only the face under the cursor. The
inspector's *Material* field does the same for the selection. Hull pieces stay
locked against moving and deleting.

## Intro camera (what players see when they join)

While players pick a team, TF2 shows the map from the *intro camera*
(`info_observer_point` with *Welcome Point* set). A map without one starts the
view at the world origin, which is usually under the floor. New maps get one
automatically, and the Problems bar warns when a map has none.

* **Intro camera** (toolbar) adds one at your current view, or opens the existing
  one, and puts you *inside* it: fly with right mouse + WASD and the camera moves
  with you. The yellow frame shows exactly what a 16:9 screen sees. Press **Done**
  or **Esc** when it looks right.
* **Drag & drop.** *Gameplay → Intro camera / Spectator camera* can be dragged onto
  the map. It is placed at eye height, aimed at the middle, and a live preview of
  its view follows the cursor while you drag.
* **Select a camera** to see its live view in the corner of the viewport. Drag it to
  move it, Shift+drag for height, **Ctrl+drag to aim it**. The inspector has *Intro
  view*, *Field of view*, *Look through* and *Move to my view*.
* Any camera also works as a spectator view in game. Only one can be the intro view;
  making a new one demotes the old.

The preview shows only what the game shows (no zones, tool brushes or editor
markers). The sky is a flat colour because the editor doesn't draw skyboxes yet.

## Control points and payload

All of these run along a route from RED's spawn door, through the middle of the map,
to BLU's. On shaped maps (T, cross, your own outline) the route goes round the walls.

* **Symmetric CP (3CP / 5CP).** Each team starts with the points on its side; the middle is
  neutral. You must hold the neighbouring point before you can capture the next, and owning
  them all wins. If the round clock runs out, it's a stalemate.
* **Attack/Defend CP.** RED owns every point (A, B, C...). BLU waits behind a setup gate,
  then captures them in order; each capture adds time. RED wins if the clock runs out.
* **Payload.** BLU pushes the bomb cart along a track past checkpoints into RED's base. More
  pushers make it faster, it rolls back if left alone, and it heals BLU players near it. Same
  setup gate and clock as attack/defend. The track follows the floor, so it climbs the central
  hill by its ramps.

Teams swap sides after each attack/defend or payload round. The wizard asks how many points
or checkpoints, the capture time and the round times. A small map may not have room for 5
points; the wizard says so and uses as many as fit.

**Reshaping the payload track:** the track's nodes are in the outliner under *Payload track*
and drawn as an orange line in the viewport, with yellow rings at the checkpoints. Drag nodes
to bend the track. Select one and use *Add node after* to add a bend, or *Remove node* to
take one out. The start, end and checkpoint nodes can be moved but not removed. The cart's
pieces are locked together; the game puts the cart at the start of the track each round, so
move the start node rather than the cart.

From the command line: `yellowhammer-cli new mymap --mode cp|ad|pl --points 3`.

## Lighting indoors

The sun only lights what can see the sky, so anything with a roof (spawn rooms,
buildings, tunnels) is dark unless it has its own lights.

* **Spawn rooms** get a grid of ceiling lights, Bright by default. Change them in the wizard
  or later under Map > Spawn lights (Dim, Normal, Bright, Very bright). Maps made before this
  get spawn lights the first time you pick a level there.
* **Light this area**: select a room's walls and roof (or a whole building, or a platform) and
  press *Light this area* in the Selection panel. It adds a grid of lights inside the selection,
  under the roof, or above a floor that has no roof. The new lights stay selected, so you can set
  them all to Dim, Normal, Bright or Very bright in one click.
* **Single lights**: drag a *Point light* from Gameplay. Selecting a light shows its brightness,
  colour (Warm, White, Cool, RED, BLU or any colour) and reach. The viewport draws two rings
  on the floor under it: the inner one is where it's at half strength, the outer one is where it
  fades out.

Lighting is calculated when the map compiles, so use Compile & Play to see the result.

## Map size and shape

The wizard's **Name & size** step has presets (small, medium, large, and long and narrow)
or a **custom size**: type any length, width and height. Values snap to 64 units and
are kept within what TF2 can compile, at most 31,680 x 31,680 x 15,808 units. The
engine's world is 32,768 units across and the compiler fails near its edge, so
Yellowhammer keeps a 512-unit margin.

The **Map shape** step sets the floor plan: rectangle, cross, T, U, H, A, hourglass,
octagon, hexagon or Z, or **Draw your own**. The preview shows where each team's spawn
room and the objective will go, and warns if something doesn't fit.

Drawing your own outline:

* **Mirrored** (default): draw the left half and the right half copies it, so both
  teams get the same map. Start and end on the blue centre line.
* **Free**: draw the whole outline. The sides can differ.
* Click to add a corner, drag corners to move them, right-click a corner to delete it,
  and click on an edge to add a corner there. *Start from...* copies a preset so you can
  tweak it. Corners snap to a grid (32 to 512 units).

Walls follow the outline, including diagonal edges.

## Shapes

| Group | Shapes |
|---|---|
| Shapes | block, wall, platform, ramp, stairs, pillar, sphere, dome, cone, pyramid, roof |
| Curves & arches | arch, wide arch, curved wall, round tower, quarter pipe, rounded platform, round platform, spiral stairs |
| Terrain | hill, small mound, plateau, ridge, boulder |
| Decor | star, star pillar, obelisk |
| Cover / Tools | crate, low cover wall, player clip |

Every shape can be resized like a block, and the inspector shows its own settings
(sides, rings, thickness, flat top, points, steps, turn...). Curved shapes are built
from several convex brushes, because Source brushes have to be convex. They are
`func_detail` by default so they don't slow down the visibility compile (untick
*Detail* if one needs to block visibility). Faces pointing up take the shape's *top*
material and steep faces its *side* material. For example, drop rock on a hill, then
Shift+drop grass on its top: every gentle slope turns to grass and the steep sides
stay rock.

## Building: rooms, cut-outs and ground

The **Build** tab of the library is where a map stops being flat.

**Buildings** are hollow pieces you can walk into, each one object: *Room* (four
walls and a roof), *Walled yard* (no roof), *Upper floor* (its own floor, for stacking),
*Corridor* and *Tunnel* (open at both ends), *Floor slab* and *Staircase*. Select a
room and the panel on the right offers a roof, a floor of its own, which sides are
open, the wall thickness and its lights. Rooms and tunnels light themselves; choose
how bright under **Lights**, or *None* to do it by hand.

**Cut-outs** remove whatever they overlap, the way holes do in TinkerCAD. Drop a
*Door*, *Wide door*, *Arched door* or *Window* on a wall and it turns to face out of
that wall and cuts through it. *Tunnel cut* bores a round passage through a hill or a
thick wall, *Box cut* is a plain block of nothing, and *Pit*, *Trench*, *Ramp down* and
*Underground tunnel* dig into the ground. Any shape can be made a cut-out (**H**, or
*Hole* in the top bar) and turned back (**S**, *Solid*), so a cylinder is a round
window and a dome is a crater. Cut-outs show as a blue outline, including through walls
and ground, so the buried ones can still be found and selected. Drag a texture onto a
cut-out to line the opening with it.

A cut-out belongs to the thing it cuts most: move, turn, lift, duplicate or delete a
room and its doors and windows go with it. A pit in the ground stays where it is.

Nothing is carved up in the project itself. A door is still a door you can drag along
the wall, resize or delete; the wall is cut into plain convex brushes only when the map
is exported, which is what Source needs.

**Ground.** New maps have ground you can dig into (256 units by default; *Ground* in
the wizard and under Map settings: flat, shallow, medium or deep). Dropping a pit on a
flat map gives it ground automatically. *Raised ground* and *Cliff* go the other way,
and *Bridge* crosses the gaps.

**Seeing inside.** Press **C** (or the knife button beside the map) for the cutaway:
everything above a height is hidden, like lifting the roofs off, and **[** and **]**
(or the slider) move that height. From outside the map the near walls of the shell are
hidden, so you look in as if into a doll's house.

## Selecting several things

Shift+click objects to add them to the selection (Shift+click again removes one), or
drag a box from an empty bit of floor. Dragging any selected object moves the whole
selection. Q/E turn the selection around its middle, and Ctrl+D and Delete copy or
remove all of it; undo takes back the whole move in one step.

**Ctrl+G** groups the selection: from then on one click selects all of it, and
Alt+click picks a single piece inside. **Ctrl+Shift+G** ungroups. *Align* in the top
bar lines the selection up (left, middle, right, front, back, bottoms, tops).
Ctrl+C, Ctrl+X and Ctrl+V copy, cut and paste under the cursor. Locked hull pieces
can be selected (for painting) but never move.

## Editor controls

Everything here is also listed under **?** in the top bar, and the strip under the map
says what the thing you're pointing at does.

| Input | Action |
|---|---|
| Right-drag | turn the view about what's under the cursor |
| Middle-drag / wheel | slide the view / zoom toward the cursor |
| Right mouse + WASD | fly (Space/Ctrl up/down, Shift faster) |
| View cube (top right) | look from the top, front, back or a side |
| V / T / F | whole map / from above / fit the selection |
| C, then [ and ] | cutaway on or off, and its height |
| Left click / drag | select (click again to cycle overlaps) / move along the ground |
| Shift + click, drag from empty floor | add to the selection, box select |
| Alt + click | select one piece inside a group |
| White squares on the selection | resize; the opposite side stays put (Shift keeps proportions) |
| Top square / arrow / round handle | height / lift / turn (15° steps, Shift for single degrees) |
| Arrow keys, PageUp / PageDown | nudge one grid step (Shift: four), up and down |
| Q / E | turn 15° (Shift: 90°) |
| D | drop onto whatever is below |
| H / S | make the selection a cut-out / solid again |
| Ctrl+G / Ctrl+Shift+G | group / ungroup |
| Ctrl+D, Ctrl+C / X / V, Delete | duplicate, copy / cut / paste, delete |
| Ctrl+A / Esc | select everything movable / nothing |
| Ctrl+Z / Ctrl+Y | undo / redo |
| G | toggle grid snapping |
| Ctrl + drag a camera | aim it |
| Shift while dropping a texture | paint one face only |
| Ctrl+S / F9 | save / Compile & Play |

Every drag has a typed alternative: sizes, position, height and angle are number
fields in the panel on the right. The older modifier drags still work (Shift+drag
up and down, Ctrl+drag to resize, Ctrl+Shift+drag for height). *View* in the top bar
can hide the zones, the hint strip and the gliding between views.

Projects are saved to `~/Documents/Yellowhammer/<map>/<map>.yhmap`. The `.vmf`
is written next to the project, so you can also open it in Hammer.

## License

Yellowhammer is released into the public domain under [The Unlicense](LICENSE): use it,
change it, sell it, ship it, no permission or credit needed. That covers the code, the
icon and logos, and the generated texture pack.

The wordmark is drawn from the Anton typeface (SIL Open Font License, which allows its use
in artwork). The interface text is set in Inter (SIL Open Font License; the subset in
`assets/fonts` ships with its licence) and the icons are Phosphor (MIT), through the
`egui-phosphor` crate. Yellowhammer's dependencies keep their own licenses (mostly MIT/Apache-2.0).
Team Fortress 2, its tools and its content belong to Valve; none of it is included here, and
Yellowhammer isn't affiliated with or endorsed by Valve.
