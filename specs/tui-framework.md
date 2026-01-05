# Amp TUI Framework (TypeScript) — Functional Specification

This document specifies the behavior of the TUI framework implemented in `amp/cli/src/tui`. It is intended as a clean behavioral reference for reimplementation (e.g. in Rust) without copying code.

Scope: the **terminal backend**, **input decoding**, **rendering model**, **widget/render-object framework**, and the **standard widget toolkit** used by Amp’s CLI TUI.

---

## 1) High-level architecture

The system is a Flutter-inspired, immediate-mode-ish framework with three related trees:

- **Widget tree**: immutable configuration objects (`Widget` subclasses).
- **Element tree**: mutable instances created from widgets, owning build context, state, and child reconciliation (`Element` subclasses).
- **Render tree**: mutable layout/paint nodes (`RenderObject` / `RenderBox`) used for hit-testing and drawing into a terminal “screen”.

Rendering is *frame-based*. A frame is composed of phases:

1. **resize** (optional, if a resize event is pending)
2. **build** (rebuild dirty elements; reconcile widget/element subtrees)
3. **layout** (layout root render object with terminal constraints)
4. **paint** (paint render tree into an offscreen cell buffer)
5. **render** (diff buffers and emit ANSI to stdout)

The core “binding” (`WidgetsBinding`) owns the terminal UI, the frame scheduler, and connects input events to focus/mouse subsystems.

---

## 2) Entry points and lifecycle

### 2.1 `WidgetsBinding`

Primary entry point: `WidgetsBinding.instance.runApp(rootWidget)`.

Behavior:

- Initialize terminal I/O and enter the alternate screen.
- Initialize terminal capability detection and (if available) RGB palette querying.
- Wrap the provided `rootWidget` in a `MediaQuery` inherited widget so children can access terminal size/capabilities.
- Mount the resulting root element (`Widget.createElement().mount()`).
- Choose a root render object (prefer root element’s `renderObject`, else first child render object) and set it as the pipeline root.
- Configure mouse hit-testing with the root render object.
- Register terminal event handlers (resize/key/mouse/paste/capability-change).
- Request an initial frame.
- Await an “exit” promise; `WidgetsBinding.stop()` resolves it.
- On exit (or error), unmount and dispose owners and deinitialize the terminal.

Global key handling:

- `Ctrl+Z` triggers suspend behavior (exit alt-screen, restore cursor/modes, SIGTSTP on Unix).

Relevant sources:

- `amp/cli/src/tui/framework/widgets-binding.ts`

### 2.2 Shutdown and cleanup

Cleanup responsibilities:

- Unmount root element (which clears `GlobalKey` associations and inherited dependencies).
- Dispose: `BuildOwner`, `PipelineOwner`, `FocusManager`, `MouseManager`.
- Remove frame callbacks from scheduler.
- `TerminalUI.deinit()` to restore terminal modes.

---

## 3) Terminal backend

### 3.1 TerminalUI responsibilities

`TerminalUI` is the OS/terminal integration layer. It:

- Owns a `TerminalInputParser` to decode stdin bytes into semantic events.
- Owns a `TerminalScreen` (double-buffered cell grid) and a `TerminalRenderer` (ANSI encoder).
- Detects terminal capabilities via probe sequences (DECRQSS, DA1, XTVERSION, etc).
- Enables/disables terminal modes:
  - alternate screen
  - mouse tracking (optionally pixel mouse)
  - bracketed paste
  - Kitty keyboard protocol
  - in-band resize reporting
  - emoji width mode
  - (optional) color palette change notifications (mode 2031)
- Supports suspend/resume (Ctrl+Z) by reverting modes before SIGTSTP and restoring them on SIGCONT.

Rendering contract:

- Widgets paint into `TerminalScreen`’s *back buffer*.
- On `TerminalUI.render()`:
  - compute a list of changed cells via `TerminalScreen.getDiff()`
  - emit batched ANSI updates via `TerminalRenderer.render(diffs)`
  - optionally position/show cursor
  - swap buffers via `TerminalScreen.present()`

Relevant sources:

- `amp/cli/src/tui/terminal/terminal-ui.ts`
- `amp/cli/src/tui/terminal/terminal-renderer.ts`

### 3.2 Screen model (cell grid)

`TerminalScreen` maintains:

- `frontBuffer`: last presented frame
- `backBuffer`: next frame being drawn
- cursor position/visibility/shape
- a “full refresh” flag that forces every cell to be emitted

Cells:

- `char: string` (a grapheme; never a disallowed control character)
- `width: number` (1 or 2+ for wide graphemes)
- `style` (fg/bg colors and attributes like bold/underline/dim/reverse)
- optional hyperlink metadata (`{ uri, id }`) for OSC 8 links

Style merging:

- If a drawn cell uses alpha (`fg.alpha` or `bg.alpha` < 1), it is blended against the existing cell/background using the terminal’s indexed palette if available.
- Wide cells cause following cells to be replaced with spaces to prevent stale remnants.

Clipping:

- Painting code may wrap the screen with a clipped adapter (`ClippedScreen` / `ClippedTerminalScreen`) that forwards writes only within a rectangle.

Relevant sources:

- `amp/cli/src/tui/terminal/terminal-cell.ts`
- `amp/cli/src/tui/terminal/terminal-color.ts`
- `amp/cli/src/tui/terminal/terminal-renderer.ts` (`CellBuffer`, `TerminalScreen`)
- `amp/cli/src/tui/terminal/clipped-screen.ts`
- `amp/cli/src/tui/terminal/terminal-screen-clip.ts`

### 3.3 Terminal capability detection

Capabilities are discovered by emitting query sequences and parsing responses. The resulting capabilities object includes (non-exhaustive):

- `syncOutput` (synchronized output mode 2026 support)
- `emojiWidth` (emoji width mode support)
- `pixelMouse` and `pixelDimensions` (for pixel coordinates)
- `kittyKeyboard` (Kitty keyboard protocol support)
- `kittyGraphics` (Kitty graphics protocol support)
- `kittyExplicitWidth` (OSC 66 explicit-width support)
- `osc52` clipboard support
- `canRgb` (truecolor support)
- `supportsCursorShape`
- `underlineSupport`
- `animationSupport` (fast/slow/disabled)
- `background` (light/dark/unknown)
- `colorPaletteNotifications`
- `scrollStep()` (terminal-dependent wheel step)

RGB palette querying:

- If the terminal provides RGB values for foreground/background/cursor and indices 0–7, `WidgetsBinding` updates the screen’s default colors and index->RGB mapping.
- Palette changes (mode 2031) trigger re-query and notify listeners; `WidgetsBinding` requests a frame.

Relevant sources:

- `amp/cli/src/tui/terminal/terminal-capabilities.ts`
- `amp/cli/src/tui/framework/widgets-binding.ts` (RGB update integration)

---

## 4) Input decoding and event shapes

### 4.1 Key events

Key events are normalized to objects shaped like:

```ts
{ type: "key", key: string, shiftKey: boolean, ctrlKey: boolean, altKey: boolean, metaKey: boolean }
```

Notable decoding rules:

- A standalone ESC byte is delayed briefly (~25ms). If no sequence follows, it emits `Escape`.
- If ESC is followed by a printable character, it is treated as `Alt+<char>`.
- Control bytes map to named keys (`Tab`, `Enter`, `Backspace`, `Escape`) and to Ctrl+letter combinations when applicable.
- CSI/Kitty keyboard responses map to special keys (`ArrowUp`, `Home`, `F1`, …) and modifiers.

Relevant sources:

- `amp/cli/src/tui/terminal/terminal-parser.ts` (`TerminalInputParser`)

### 4.2 Paste events (bracketed paste)

Paste events are emitted as:

```ts
{ type: "paste", text: string }
```

Behavior:

- When bracketed paste is active, `CSI 200 ~` begins paste buffering, and `CSI 201 ~` ends it and emits a paste event.
- The terminal UI normalizes pasted text (e.g. line endings) before dispatch.

Relevant sources:

- `amp/cli/src/tui/terminal/terminal-parser.ts`
- `amp/cli/src/tui/terminal/terminal-paste.ts`
- `amp/cli/src/tui/terminal/terminal-ui.ts`

### 4.3 Mouse events

Raw SGR mouse is decoded into:

```ts
{
  type: "mouse",
  action: "press" | "release" | "move" | "scroll",
  button: "left" | "middle" | "right" | "wheel_up" | "wheel_down" | "unknown",
  x: number, y: number,                // 0-based cell coords OR fractional cell coords from pixel mouse
  modifiers: { shift: boolean, ctrl: boolean, alt: boolean, meta: boolean },
  drag: boolean                        // true for move while pressed
}
```

Coordinate modes:

- Default: x/y are `event.x - 1`, `event.y - 1` (cell coordinates).
- Pixel mouse: x/y are converted to cell units using per-cell pixel dimensions.

Relevant sources:

- `amp/cli/src/tui/terminal/terminal-mouse.ts`
- `amp/cli/src/tui/terminal/terminal-ui.ts`

### 4.4 Resize and focus events

- Resize events come from SIGWINCH and optionally from “in-band resize” CSI sequences; the terminal UI debounces SIGWINCH.
- Focus-in/focus-out is propagated from CSI focus reporting.

Relevant sources:

- `amp/cli/src/tui/terminal/terminal-ui.ts`
- `amp/cli/src/tui/terminal/terminal-parser.ts` (in-band resize/focus CSI)

---

## 5) Widget framework

### 5.1 Core types

#### Widget

- Abstract base class with optional `key`.
- Widgets are immutable configuration; they create elements via `createElement()`.
- Update compatibility is determined by `Widget.canUpdate(other)`:
  - same constructor, and
  - either both keys undefined, or both keys defined and `key.equals()` is true

Key types:

- `ValueKey(value)`: equality by value.
- `GlobalKey(label?)`: unique identity; enforces single use in the widget tree; exposes `currentElement/currentWidget`.

Relevant sources:

- `amp/cli/src/tui/framework/widget.ts`
- `amp/cli/src/tui/framework/key.ts`

#### Element

Elements are the mutable mounted instances that:

- Track parent/children, mounted state, dirty flag, and cached depth.
- Support `markNeedsRebuild()` which schedules a rebuild via the build scheduler hook.
- Support inherited dependencies:
  - `dependOnInheritedWidgetOfExactType(Type)` walks ancestors to find an `InheritedElement`.
  - Dependents are tracked so they can be notified and cleaned up on unmount.

#### BuildContext

Build-time helper attached to elements. Provides:

- ancestor queries (element/widget/state)
- inherited widget lookup
- render object lookup (`findRenderObject()`)

Relevant sources:

- `amp/cli/src/tui/framework/build-context.ts`

### 5.2 Stateless and stateful widgets

#### `StatelessWidget`

- Element builds a child widget on mount and on update.
- Reconciliation:
  - if existing child can update -> `child.update(newWidget)`
  - else unmount old child and mount a new child element.

Relevant sources:

- `amp/cli/src/tui/framework/stateless-widget.ts`

#### `StatefulWidget` and `WidgetState`

State lifecycle:

- `initState()` called on mount
- `didUpdateWidget(oldWidget)` called on widget update
- `dispose()` called on unmount
- `setState(fn?)` runs `fn` then marks element as needing rebuild; throws if called after dispose.

Stateful element reconciliation includes render-tree bookkeeping when a rebuilt child changes type/key:

- Find the nearest ancestor element that owns a render object.
- If replacing a child with a different render object, detach/drop the previous render object from that ancestor (or detach from root if none).
- Mount the new child element.
- Adopt/attach the new render object back into the ancestor (or attach it if it’s now a root).
- Mark the new render object as needing layout.

Relevant sources:

- `amp/cli/src/tui/framework/stateful-widget.ts`
- `amp/cli/src/tui/framework/state.ts`

### 5.3 Inherited widgets (dependency propagation)

Inherited widgets provide values down the tree and can notify dependents on update. The framework includes:

- `MediaQuery(data, child)`: provides terminal size and capabilities to descendants; updated on resize and capability changes.
- `Theme(data, child)`: provides color schemes; may derive colors from terminal RGB palette.
- `ForceDim(forceDim, child)`: toggles dim rendering for certain decorations (e.g. borders).

Relevant sources:

- `amp/cli/src/tui/framework/widget.ts` (`InheritedWidget`, `MediaQuery`)
- `amp/cli/src/tui/framework/widgets/theme.ts`
- `amp/cli/src/tui/widgets/primitives/force-dim.ts`

---

## 6) Render objects, layout, paint, hit-testing

### 6.1 RenderObject / RenderBox contract

`RenderObject`:

- Owns parent/children and attach/detach state.
- `markNeedsLayout()` and `markNeedsPaint()` are no-ops if not attached.
- Layout invalidation propagates upward; the root triggers a pipeline “layout requested” hook.

`RenderBox` adds:

- `size: { width, height }`
- `offset: { x, y }` relative to parent
- `layout(constraints)` which caches constraints and calls `performLayout()` when needed.
- Intrinsic sizing hooks (`getMinIntrinsicWidth`, etc).
- Paint that:
  - clears `_needsPaint`
  - paints children, applying child offsets
  - clips paint calls to the terminal bounds for performance

Constraints:

- `BoxConstraints(minWidth, maxWidth, minHeight, maxHeight)`
- `tight`, `loose`, `tightFor`, `loosen`, `tighten`, `enforce`, `constrain`, `biggest`, `smallest`
- `constrain()` asserts that target width/height are finite (infinite indicates a layout bug).

Relevant sources:

- `amp/cli/src/tui/framework/render-object.ts`

### 6.2 RenderObjectWidget and element/render-tree wiring

RenderObject widgets create and update render objects:

- `LeafRenderObjectWidget`: creates a render object with no children.
- `SingleChildRenderObjectWidget`: owns one child element; adopts/removes the child’s render object.
- `MultiChildRenderObjectWidget`: owns multiple child elements; reconciles children and adopts/drops render objects.

Multi-child reconciliation:

- Fast-path match from the start while widgets are updatable.
- Fast-path match from the end while widgets are updatable.
- For the remaining middle range:
  - keyed widgets are matched via `key.toString()` lookup (not by `equals()` directly).
  - unkeyed widgets are matched by first compatible old unkeyed child.
- Old unmatched children are deactivated (unmounted) and removed from the render object.

Relevant sources:

- `amp/cli/src/tui/framework/render-object-widget.ts`

### 6.3 Hit-testing

Hit testing operates over the render tree to produce a list of hit targets with local coordinates:

- `RenderObjectHitTester.hitTest(root, position)` returns `HitTestResult` with an ordered list of `{ target, localPosition }` entries.
- `RenderBox.hitTest(result, globalPosition, parentOffsetX, parentOffsetY)` checks bounds, adds itself, then tests children in reverse order (front-to-back).
- Some render objects set `allowHitTestOutsideBounds = true` (e.g. overlays) so that children outside parent bounds can still receive events.

There is a fallback `installRenderObjectHitTest()` that monkey-patches `RenderObject.prototype.hitTest` for render objects that don’t implement it, using `size`/`offset` heuristics.

Relevant sources:

- `amp/cli/src/tui/framework/render-object-hit-tester.ts`
- `amp/cli/src/tui/framework/render-object.ts` (`RenderBox.hitTest`)

---

## 7) Scheduling and frame pipeline

### 7.1 Frame scheduler phases

`FrameScheduler`:

- `requestFrame()` schedules `executeFrame()` via `setImmediate` (coalescing multiple requests).
- A frame runs phases in order: `build` → `layout` → `paint` → `render` (plus `resize` as an early build-phase callback).
- Phase callbacks are registered with:
  - phase name (`build`/`layout`/`paint`/`render`)
  - priority (lower first)
  - identifier and debug name
- Post-frame callbacks run after all phases (and can schedule another frame).

Relevant sources:

- `amp/cli/src/tui/framework/widget-scheduler.ts`

### 7.2 Build owner (dirty elements)

`BuildOwner` tracks dirty elements:

- `Element.markNeedsRebuild()` marks itself dirty and calls `BuildOwner.scheduleBuildFor(element)`.
- During the build phase, `buildScopes()`:
  - repeatedly drains the dirty set until empty
  - sorts elements by depth (parents before children)
  - calls `element.performRebuild()` and clears its dirty flag
  - records stats (count and timing)

Errors during rebuild are logged and do not crash the whole build loop.

Relevant sources:

- `amp/cli/src/tui/framework/widget-scheduler.ts`
- `amp/cli/src/tui/framework/widget.ts` (`Element.markNeedsRebuild`)

### 7.3 Pipeline owner (layout/paint requests)

`PipelineOwner`:

- Tracks root constraints derived from terminal size.
- Requests frames when render objects request layout/paint.
- Layout flush:
  - if root has `needsLayout`, calls `root.layout(rootConstraints)`
- Paint flush:
  - clears `needsPaint` for queued nodes
  - actual painting is performed by `WidgetsBinding.paint()` by traversing the render tree from the root.

Relevant sources:

- `amp/cli/src/tui/framework/pipeline-owner.ts`
- `amp/cli/src/tui/framework/widgets-binding.ts` (`paint()`)

### 7.4 Scheduler hooks

Non-global framework code uses `getBuildScheduler()` and `getPaintScheduler()` hooks rather than directly depending on `WidgetsBinding`.

- `WidgetsBinding` initializes these hooks to route scheduling to its `BuildOwner` and `PipelineOwner`.
- In test environments, uninitialized hooks return no-op schedulers.

Relevant sources:

- `amp/cli/src/tui/framework/scheduler-hooks.ts`

---

## 8) Focus and keyboard routing

### 8.1 Focus nodes and manager

Focus is managed independently of the widget tree via `FocusNode` and a singleton `FocusManager`.

Key points:

- Focus nodes form a tree (parent/children) rooted at an unfocusable root scope.
- Nodes can request focus if `canRequestFocus` and attached to the focus tree.
- `primaryFocus` is the node that receives key/paste events first; events bubble up through node parents until handled.
- A “focus stack” remembers previously focused nodes; unfocusing pops back to a previous focusable node.
- Focus traversal: `focusNext()` / `focusPrevious()` over a cached pre-order list of focusable nodes (skipping `skipTraversal` nodes).

`WidgetsBinding` key pipeline:

1. notify raw key callbacks registered via `WidgetsBinding.on("key", cb)`
2. run `keyInterceptors` (first to return true stops handling)
3. route to `FocusManager.handleKeyEvent(event)`
4. fall back to global key handler (e.g. Ctrl+Z)

Paste events are routed similarly via `FocusManager.handlePasteEvent`.

Relevant sources:

- `amp/cli/src/tui/input/focus-manager.ts`
- `amp/cli/src/tui/framework/widgets-binding.ts`

---

## 9) Mouse system

### 9.1 MouseManager

`MouseManager`:

- Uses the root render object for hit-testing.
- Translates terminal mouse events into higher-level events delivered to render objects with `handleMouseEvent`.
- Tracks hovered regions, drag targets, last mouse position, and click counts.

Mouse event dispatch:

- **move**:
  - compute current mouse regions under pointer
  - send `exit` to regions no longer hovered
  - send `enter` to newly hovered regions
  - send `hover` to currently hovered regions with hover listeners
  - update terminal cursor shape based on deepest region’s requested cursor
- **press (left/middle/right)**:
  - compute click count (double-click by time+distance thresholds)
  - emit `click` to targets (front-to-back) until an opaque region consumes it
  - for left press, capture “drag targets” (front-to-back until opaque) so subsequent drags/releases are delivered even if pointer moves away
- **drag**:
  - delivered to captured drag targets with `deltaX/deltaY` and consistent local coordinates based on the press-time offset
- **release**:
  - delivered to drag targets if present; otherwise to current targets
  - also notifies global release callbacks
- **scroll**:
  - delivered to targets until opaque

Global callbacks:

- `addGlobalClickCallback(cb)` receives `{ event, globalPosition, mouseTargets, clickCount }`.
- `addGlobalReleaseCallback(cb)` fires on any release.

Hover restoration:

- After resize, `WidgetsBinding` schedules `mouseManager.reestablishHoverState()` post-frame to recompute hover/enter state at the last known mouse position.

Relevant sources:

- `amp/cli/src/tui/framework/mouse/mouse-manager.ts`
- `amp/cli/src/tui/framework/mouse/mouse-events.ts`

### 9.2 MouseRegion widget

`MouseRegion` is a `SingleChildRenderObjectWidget` that installs a `MouseRegionRenderObject` with handlers:

- `onClick`, `onEnter`, `onExit`, `onHover`, `onScroll`, `onDrag`, `onRelease`
- `cursor` (desired pointer shape)
- `opaque` (if true, stops propagation to lower targets)

Layout/paint:

- Sizes itself to the child.
- Paints the child at its own offset.

Relevant sources:

- `amp/cli/src/tui/framework/widgets/mouse-region.ts`

---

## 10) Standard widget toolkit (selected)

The framework includes a set of widgets/render objects used to build most UI.

### 10.1 Layout primitives

- `Container`: applies optional margin/padding, background fill, and a border decoration; passes constraints to its child; supports `ForceDim` inherited flag to dim border drawing.
  - Borders are drawn using box-drawing characters; “rounded” style uses `╭╮╰╯`.
- `Padding`: insets child layout and hit-testing by an `EdgeInsets`.
- `SizedBox`: forces a child to a fixed size, expand-to-max, or shrink-to-zero.
- `Flex` (`Row`/`Column`) with flex parent data (`Expanded`/`Flexible` pattern):
  - lays out inflexible children first, then distributes remaining space to flex children.
  - positions children according to main/cross axis alignment and size policies.
- `Stack` + `Positioned` parent data:
  - non-positioned children determine size (depending on fit), positioned children are laid out and offset based on constraints.
  - stack render objects allow hit-testing outside bounds to support overlays.
- `Align`: centers a child and optionally shrink-wraps using width/height factors.
- `ClipRect`: clips child painting to its own bounds using a clipped screen adapter.

Relevant sources (non-exhaustive):

- `amp/cli/src/tui/widgets/primitives/container.ts`
- `amp/cli/src/tui/widgets/primitives/padding.ts`
- `amp/cli/src/tui/widgets/primitives/edge-insets.ts`
- `amp/cli/src/tui/widgets/primitives/sized-box.ts`
- `amp/cli/src/tui/widgets/primitives/flex.ts`
- `amp/cli/src/tui/widgets/primitives/stack.ts`
- `amp/cli/src/tui/widgets/primitives/align.ts`
- `amp/cli/src/tui/widgets/primitives/clip-rect.ts`

### 10.2 Scrolling

Core pieces:

- `ScrollController`
  - tracks integer line-based `offset` and `maxScrollExtent`
  - supports “follow mode” (auto-stick-to-bottom when content grows and previously at bottom)
  - supports animated scrolling via a timer updating the offset
- `Scrollable` / `ScrollView`
  - wraps content in a `FocusWidget` so it can handle keyboard scrolling.
  - wraps viewport in a `MouseRegion` to handle scroll-wheel events.
  - default keybindings include arrows, vim keys (`j/k`, `h/l`), `PageUp/Down`, `Home/End`, `g`/`G`, and Ctrl+`u`/`d`.
- `ScrollViewportRenderObject`
  - lays out child with an unbounded constraint in scroll direction
  - sets child offset to `-scrollOffset`
  - paints child through a clipped screen rectangle (viewport clipping)
  - updates controller max scroll extent if the child exposes `getTotalContentHeight()`
  - supports bottom positioning if content is shorter than viewport and child returns position `"bottom"`
- `Scrollbar`
  - renders a right-side thumb with sub-cell granularity using block characters
  - supports clicking track to page and dragging thumb

Relevant sources:

- `amp/cli/src/tui/widgets/scroll-controller.ts`
- `amp/cli/src/tui/widgets/scroll-view.ts`
- `amp/cli/src/tui/widgets/scrollbar.ts`
- `amp/cli/src/tui/widgets/primitives/scroll-helpers.ts` (ensure-scroll-visible helper)

### 10.3 Overlays

Two overlay mechanisms exist:

1. `Overlay` / `OverlayEntry`:
   - `OverlayState` maintains an ordered list of entries with insert/remove/rearrange.
   - The overlay builds an `OverlayStack` (a render-box stack allowing hit-testing outside bounds).
2. `OverlayContainer`:
   - a convenience widget that uses a `Stack` to render a base child plus grouped overlay rows at top/bottom with left/center/right alignment.

Relevant sources:

- `amp/cli/src/tui/widgets/overlay.ts`
- `amp/cli/src/tui/widgets/overlay-container.ts`

### 10.4 Rich text, hyperlinks, and selection

`Text` is a leaf render-object widget that paints styled graphemes:

- Input model: `TextSpan` tree with optional `TextStyle`, hyperlink metadata, and per-span `onClick` callbacks.
- Layout model:
  - splits text into grapheme clusters
  - computes cell widths with support for emoji/wide East Asian, optionally adjusted by terminal capabilities
  - wraps by words for bounded widths
  - supports `textAlign` (left/center/right), `maxLines`, and overflow (`clip`, `ellipsis`, `fade`, `visible`)
- Paint model:
  - writes cells directly into the terminal screen buffer
  - supports OSC 8 hyperlinks (unless terminal is a JetBrains terminal where hyperlink support is avoided)
  - maintains per-character positions to enable hit-testing and selection overlays
- Mouse integration:
  - if any spans have `onClick`, hover changes cursor to pointer when over a tappable span and click triggers the span handler
- Selection integration:
  - when `selectable`, the render object registers with an inherited selection area (`InheritedSelectionArea`) if present
  - selected ranges are drawn either as a background selection color or as a “copy highlight” mode

Relevant sources:

- `amp/cli/src/tui/framework/widgets/rich-text.ts`
- `amp/cli/src/tui/framework/widgets/link.ts` (Hyperlink widget; opens files/URLs and can trigger image previews)

---

## 11) Debugging and instrumentation

### 11.1 Frame stats overlay

An optional overlay draws:

- last + p99 timings for frame and phases (build/layout/paint/render)
- last + p99 input handler times for key and mouse events

`WidgetsBinding` records per-event timings and draws the overlay during paint when enabled.

Relevant sources:

- `amp/cli/src/tui/debug/frame-stats-overlay.ts`
- `amp/cli/src/tui/framework/widgets-binding.ts`

### 11.2 Widget tree debugger (HTTP)

Optional inspector:

- Runs a localhost HTTP server (default port 9876).
- Periodically snapshots:
  - widget tree
  - element tree (including dirty/mounted)
  - render tree (constraints/size/offset/needsLayout/needsPaint)
  - recent keystrokes and focus path handling outcomes
- Exposes endpoints:
  - `GET /health`
  - `GET /widget-tree`
  - `GET /focus-tree`

Relevant sources:

- `amp/cli/src/tui/debug/widget-tree-debugger.ts`

---

## 12) Behavioral invariants and porting notes

The TS implementation relies on several invariants that should be preserved for functional parity:

- Widgets are immutable; all mutation happens in elements/state/render objects.
- A `GlobalKey` can appear only once in the widget tree at a time and retains an element pointer while mounted.
- Rendering is single-threaded and serialized by the frame scheduler; multiple “requests” coalesce into one frame.
- Layout uses integer-ish cell units; render objects may round offsets to integers when setting them.
- Paint is performed into a double-buffered cell grid; terminal output is minimized by diffing.
- Hit-testing order is “front-to-back” by iterating children in reverse; opaque mouse regions stop propagation.
- Resizes update constraints, mark the screen for refresh, and force a rebuild; hover is recomputed post-frame.
