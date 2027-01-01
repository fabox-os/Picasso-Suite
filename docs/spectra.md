# Spectra serial compositing

The Spectra workspace now shows the actual ordered processing stages of a selected
video clip, rather than a decorative MediaIn/MediaOut diagram. No separate
composition data or duplicate effects engine is introduced. Every change uses
existing project commands and is saved and undoable.

- Open **Effects > Compositing Effects > Nodes** to focus Spectra. A selected
  timeline video clip is shown at its playhead; from another page, the command
  moves to the start of the selected clip if needed.
- The left viewer shows the corresponding raw source frame; the right shows the
  whole rendered timeline using the same final compositor as Deliver.
- **Effects > Add Tool (Compositing)** or **+ Add tool…** opens the searchable list
  of built-in video effects. A tool joins the active clip's ordered stack after
  the selected intrinsic-effect node, or after the color grade if MediaIn/Color
  is selected. Up to 16 built-in effects per clip. Click any actual tool node to
  edit its enable state, amount and supported parameters, move earlier/later or
  remove it. The parameter controls are shared with Edit's Inspector.
- The graph includes MediaIn, Color (opens the existing grading workspace), each
  built-in effect, any native OpenFX filters, the clip's actual Transform stage
  (the same crop/position/scale/rotation and keyframe controls as Edit), and
  MediaOut. It scrolls horizontally for long stacks. Transform and OpenFX
  animation are available from the Inspector's modifiers tab. Built-in effect
  amount animation and arbitrary branch/merge/particle graphs are not claimed.
- **OpenFX…** allows the same explicitly trusted local CPU filters described in
  [the OpenFX guide](openfx-cpu.md). Native filters run after intrinsic effects.
- **Playback > Effects Memory Cache** enables or disables reuse of finished
  composed frames in the 1 GiB bounded RAM cache; switching it off releases the
  cache's references immediately. This leaves disk renders and the one displayed
  frame available. The Spectra footer reports measured RAM cache use, not a
  placeholder memory utilization. Disk cache deletion remains separate.

The supported Spectra graph is a **serial picture-processing pipeline**, not
complete DaVinci Fusion node-graph parity. Branching merge nodes, arbitrary
particle simulations and freehand compositing paint remain unimplemented.
