# Hardware validation

The API mapping ledger records source mappings, not proof of hardware behaviour.
`scripts/hardware-report.py` runs each `safe_api` scenario in a separate process,
records its output and any `HARDWARE_SKIP` reason, and associates only explicitly
mapped declarations with those scenarios. `exercised_in_scenario` means the
listed scenario completed; it is not an exhaustive guarantee for every argument,
GPU or OS version. Everything else remains `not_verified` unless the scenario
failed or was skipped. The JSON includes the revision, hashes of modified files,
OS, device and the Metal validation setting.

Use an output directory and Cargo target directory on the desired volume:

```sh
export CARGO_TARGET_DIR=/path/to/metal-rust-test-target
MTL_DEBUG_LAYER=1 python3 scripts/hardware-report.py \
  --output "$CARGO_TARGET_DIR/hardware-report.json"
```

Add `--window` to display a small test window and require the drawable's
`addPresentedHandler` callback with a nonzero `presentedTime`. This option needs
a graphical session and records a failure when the frame is skipped or the
callback times out. The non-window drawable smoke test verifies GPU completion
and the presentation call, not on-screen presentation. The standalone
`tools/metal4-window-smoke/NativeReference.swift` is a native AppKit/Metal
control for diagnosing that distinction; it can also fail in the same session.
Neither program creates a GPU trace.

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
