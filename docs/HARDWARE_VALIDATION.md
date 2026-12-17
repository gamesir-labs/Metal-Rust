# Hardware validation

The API mapping ledger records source mappings, not proof of hardware behaviour.
`scripts/hardware-report.py` runs each `safe_api` scenario in a separate process,
records its output and any `HARDWARE_SKIP` reason, and associates only explicitly
mapped declarations with those scenarios. `exercised_in_scenario` means the
listed scenario completed; it is not an exhaustive guarantee for every argument,
GPU or OS version. Everything else remains `not_verified` unless the scenario
failed or was skipped. The JSON includes the revision, hashes of modified files,
OS, device and the Metal validation setting.

A scenario can emit `HARDWARE_PARTIAL:` when the GPU work completes and returns
readable output, but the output does not demonstrate the feature's expected
result. The report records the diagnostic as `partial` with the emitted reason.

Use an output directory and Cargo target directory on the desired volume:

```sh
export CARGO_TARGET_DIR=/path/to/metal-rust-test-target
MTL_DEBUG_LAYER=1 python3 scripts/hardware-report.py \
  --output "$CARGO_TARGET_DIR/hardware-report.json" \
  --timeout 60
```

`--timeout` applies to each Cargo and window-smoke subprocess. The selected
value is stored in the JSON report; values below one second are rejected.

Add `--window` to display a test window, capture the screen, check for the
rendered clear color, and separately check the drawable's
`addPresentedHandler` callback and `presentedTime`. Screen pixels and the
callback time are separate evidence: a captured frame with zero `presentedTime`
is recorded as visible pixels passed and timestamp failed. This option needs a
graphical session. The non-window drawable smoke test verifies GPU completion
and the presentation call, not on-screen presentation. The standalone
`tools/metal4-window-smoke/NativeReference.swift` is a native AppKit/Metal
control for diagnosing that distinction. Neither program creates a GPU trace.
The window smoke invokes `tools/metal4-window-smoke/CaptureWindow.swift` while
the window is still open. It finds the system window ID by title and captures
only that window, avoiding desktop-coordinate and Retina-scale assumptions.
On the current Apple M6/macOS 27.2.1 session, window 2160 produced a 752x624
image with 33,857 sampled pixels matching the Metal 4 clear color. All 117
presented callbacks still report `presentedTime == 0`. A native
AppKit/legacy Metal control also captured the expected color but reported zero
for all 39 callbacks. The window image proves the rendered output is visible;
the timestamp behavior remains failed and unresolved on this OS/session.

Additional presentation diagnostics on the same host:

- A Metal-Rust single-frame run produced one callback for drawable ID 0,
  `presentedTime == 0`, and a window-ID capture with the expected color.
- Native Metal immediate presentation produced 39 callbacks, all with a zero
  final timestamp; enabling `presentsWithTransaction` produced 32 callbacks,
  also with a zero final timestamp.
- Native Metal single-frame `presentAtTime(CACurrentMediaTime() + 0.25)` produced
  one callback for drawable ID 0 with a zero timestamp.
- Calling `MTLDrawable.present()` directly from a native Swift control produced
  one callback and a zero timestamp, matching command-buffer presentation.
- Toggling `CAMetalLayer.displaySyncEnabled` both on and off in native Swift and
  Metal-Rust window smokes left the result unchanged: expected pixels were
  visible and `presentedTime` was zero. The Rust smoke also verifies
  `Layer::with_device` and its pixel-format round trip on the main thread.

These results rule out continuous submission rate and the Rust FFI timestamp
selector/type, presentation entry point, display synchronization flag, and
continuous submission rate as the sole cause. The timestamp remains unresolved
at the window-server/driver/runtime boundary on this host. The native Swift
control accepts `--drawable-present`, `--display-sync-on`, and
`--display-sync-off` for reproducing these comparisons.

The main-thread window smoke also creates a `CAMetalLayer` with no device,
checks its initial device state and configures its pixel format before setting
the rendering device. It verifies device, pixel format, framebuffer-only,
drawable size/count, and display-sync property round trips. It also acquires and
presents a drawable through the legacy Metal command queue, then
renders/presents through Metal 4. This covers the main-thread-only layer and
drawable paths that libtest cannot exercise from its worker threads.
Capture-session startup is
reported separately for both SDK destinations. On this host,
`supportsDestination` returns `false` for GPU Trace documents and Xcode Developer
Tools; both start attempts return `MTLCaptureErrorDomain` code 1
(`MTLCaptureErrorNotSupported`) with `Capture layer is not inserted.`. The report
marks this scenario `skipped` with both capability results and native error
details, rather than treating every Metal error as an environment skip. A
destination that advertises support but fails to start is a test failure.

MetalFX tests cover spatial and temporal scaling, interpolation and temporal
denoising with numerical readback. The temporal test changes the input while
retaining history; the denoiser test also compares output variance for a synthetic
checkerboard against its input variance. These cases do not establish visual
quality for arbitrary motion, exposure, jitter, noise or scene content. The
interpolation test currently uses identical static frames.

Window handling requires a borrowed `raw_window_handle::WindowHandle`, held
while attaching the layer. Raw handles have no lifetime guarantee and are not
accepted by the safe interface. Test the library on other OS releases and GPU
families before generalising results from any one machine.
