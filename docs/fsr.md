# AMD FidelityFX Super Resolution (FSR) on Vulkan

The optional `fsr` feature attaches AMD's DLSS-equivalent temporal upscaler to
the Solarik realtime compositor. It is the AMD counterpart of the fork's DLSS
Ray Reconstruction / Super Resolution path and follows the same integration
shape as the [`nrd` feature](nrd.md): an optional feature, a dedicated `-wgpu`
bindings crate, a per-view native controller and a feature-gated node hook.

**FSR is dynamically linked.** `crates/fsr-wgpu` (`solarik-fsr-wgpu`) binds the
FidelityFX SDK's five-function *FfxApi* C ABI and resolves it at runtime with
`libloading`. No AMD binary is a link input, so `cargo check`, `cargo test` and
`cargo build` need no SDK, no DLL, no environment variable and no account.
When no provider is present the renderer reports FSR as unavailable and keeps
native resolution — the same graceful fallback as an unsupported DLSS mode in a
consuming application. AMD's own `ffx_api_loader.h` recommends exactly this
`LoadLibrary` + `GetProcAddress` approach.

## Files

- `crates/fsr-wgpu/` — `solarik-fsr-wgpu`: `#[repr(C)]` FfxApi bindings,
  runtime loader, wgpu→Vulkan handle conversion, DLSS-style quality API.
- `crates/fsr-wgpu/src/abi.h` — the pinned C declarations (provenance only).
- `src/realtime/fsr.rs` / `fsr.wesl` — per-view `ViewFsr`, compose pipeline and
  the `upscale()` hook called after NRD in `src/realtime/node.rs`.
- `src/realtime/mod.rs` — `FsrQualityMode` component enum and
  `SolarikLighting::{fsr, fsr_quality, fsr_sharpness}`.
- `build_support/native.rs`, `native/`, `.cargo/config.toml`, `.gitattributes` —
  optional native-artifact deployment.
- `tests/fsr.rs`, `crates/fsr-wgpu/tests/abi.rs` — CPU-only checks, including
  FFI round-trip tests against an in-process stub provider.
- `crates/fsr-wgpu/examples/fsr_probe.rs` — runnable provider-availability probe;
  opens no window or GPU device.

## Provider and access (no sign-in)

Source and signed Windows binaries are public and MIT-licensed at
<https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK>, pinned at tag
**v2.4.0** in [native/artifacts.json](../native/artifacts.json). There is **no
developer account, EULA gate or login** (unlike NVIDIA DLSS). The 2.4.0 loader
(`amd_fidelityfx_loader_vk.dll` / `_dx12.dll`) resolves per-effect DLLs beside
itself: upscaler, frame generation (Vulkan), denoiser / radiance cache /
frame generation (DX12). AMD publishes **no prebuilt Linux `.so`** and **no
Vulkan build of Ray Regeneration or radiance cache**; Linux provider libraries
are built from the MIT source with `-DFFX_API_BACKEND=VK_X64` (decision D6).
[native/README.md](../native/README.md) owns the artifact record.

Search order, first match wins: `FSR_DLL` (exact path), `FSR_RUNTIME_DIR`,
`FSR_NATIVE_LIBS/<TARGET>/ffx` and finally the platform loader path
(executable directory / system path). `FSR_BACKEND_VK_TYPE` pins the version-
specific backend descriptor discriminator; SDK 2.4.0 uses `0x01000003` and
1.1.x used `0x00000003` (both retried at context creation). `0x02000003` is the
Xbox backend id, not a Vulkan type.

## SDK 2.4.0 effect bindings

`crates/fsr-wgpu/src/effects.rs` mirrors the additional FfxApi descriptors with
`#[repr(C)]` types, compile-time size assertions and in-process stub-FFI tests:
upscaler version (`0x0001000b`), DX12 backend (`0x00000002`), denoiser /
FSR Ray Regeneration (`0x00050000`), radiance cache (`0x00060000`) and frame
generation (`0x00020000`), plus provider-version enumeration/override. Layouts
were cross-checked against the MSVC-compiled C declarations recorded in
`src/abi.h`.

`crates/fsr-wgpu/src/effect.rs` now gives these effects a **real call path**,
not just data: `EffectContext` owns one FfxApi context for the denoiser (RR),
radiance cache or frame generation and issues `ffxCreateContext` → `ffxQuery` →
`ffxDispatch` → `ffxDestroyContext` through the same runtime-loaded 5-function
ABI as the upscaler. The create + backend descriptor chain is boxed/pinned for
the context lifetime; dispatch validates the header kind and, on Vulkan, injects
the live `VkCommandBuffer` from a wgpu encoder (`dispatch_vulkan`). DX12 effects
pass a raw `ID3D12Device*`/command-list pointer from the app's HAL interop.
`EffectKind::from_create_desc`/`from_dispatch_desc` bridge the resolved
`EffectChainPlan` (`src/realtime/effects_chain.rs::effect_create_descs`) to the
context factory. Headless stub-FFI tests drive the full chain for all three
effects; no DLL/GPU/window is needed. The neural radiance cache is not
integrated (it needs prediction/training buffers Solari does not produce).

## Ray Regeneration (DX12 denoiser)

`src/realtime/fsr_effects.rs` + `fsr_rr.wesl` denoise Solari on DX12, where NRD
(SPIR-V only) cannot run, mirroring the NRD integration:

- Inputs come from Solari's `NRD_SIGNALS` split lighting (diffuse/specular radiance,
  hit distance in alpha; requires the `nrd` feature for the signals).
- `prepare_fsr_rr` divides out first-bounce albedo (the NRD factors, passed
  separately with `NON_ENCODED_ALBEDO`), writes world-space octahedral normals with
  perceptual roughness (material 0), signed view-space z (empty pixels `-1e6`, outside
  `linearDepthBounds`, pass through) and Bevy UV motion plus the view-z delta
  (`motionVectorScale = (-1, -1, 1)`). Signals: `INDIRECT_DIFFUSE | INDIRECT_SPECULAR`.
- View/projection matrices are copied as-is (glam column-major = FFX row-major
  with row vectors); jitter uses the upscaler's sign.
- The `FfxApi` dispatch records raw D3D12 commands into its own encoder between the
  wgpu prepare and resolve passes; wgpu rejects mixing raw and wgpu encoding on one
  encoder (the previous placeholder panicked here). `resolve_fsr_rr` remodulates
  and adds emission into the view target.
- Normals are mirrored into the visible hemisphere (`view_facing_normal`), as in
  shading. A mapped normal past the viewer's horizon otherwise reads as back-facing
  and the pixel comes out black: twinkling dashes along grazing tile joints.
- `disocclusion_threshold` scales the provider's default by pixel footprint. The
  default suits a 1080p input; at 360p the jittered depth of one sloped surface
  exceeds it, so static edges lost their history every frame.
- A context is destroyed only after `wait_on_drop` has drained the device; the
  provider frees resources that submitted command lists still use.
- `SOLARIK_FSR_RR=0` skips denoising for A/B comparison.
- Measured RX 9070 XT: brightness matches the Vulkan NRD reference in static
  regions (1296x759, Performance); RT + FG x2 presents 72.7/s at 36.4 rendered/s
  (1600x900, Quality).

## Frame generation presentation

FSR FG only adds frames through AMD's **frame-generation swapchain**, so the
swapchain is installed underneath wgpu (`crates/fsr-wgpu/src/frame_generation.rs`,
driven by `src/frame_generation.rs`):

- DX12: `install_presentation` registers wgpu-hal's
  `Dx12SwapchainHooks::create_swapchain_for_hwnd`, so window swapchains are created
  by `ffxCreateContextDescFrameGenerationSwapChainForHwndDX12` (+ version 4.0.0
  descriptor). Wrapping an existing swapchain is not used: the provider releases
  the input and recreates on the same HWND while wgpu-hal still holds a reference.
- Vulkan: the provider needs four distinct queues (game, async compute, present,
  image acquire). `register_frame_generation_queues` raises queue counts in the
  create-device callback (`fsr_device_init`); `install_presentation` routes
  wgpu-hal's `VulkanSwapchainInterceptor` through
  `ffxQueryDescSwapchainReplacementFunctionsVK`, recreating in place on resize.
  `VkSwapchainCreateInfoKHR` is embedded **by value** in the create descriptor.
  The present queue prefers a spare queue in a graphics+compute family so the
  provider composes on it without queue-family ownership transfers.
- Vulkan swapchain format: the provider creates its replacement, interpolation and
  composition images in the swapchain's format with STORAGE usage and no
  mutable-format flag. sRGB formats have no storage support (measured RX 9070 XT:
  `R8G8B8A8_SRGB`/`B8G8R8A8_SRGB` false, UNORM true), so generated frames were
  black and the screen flickered. `provider_swapchain_info` hands the provider the
  UNORM equivalent; wgpu keeps rendering through sRGB views, as with DXGI on DX12.
  The frame-generation context's `backBufferFormat` is that UNORM format on both
  backends (it must equal the swapchain's `presentColor` format).
- Per frame the window view calls `record_frame`: `ffxConfigure` with the proxy
  swapchain and a dispatch callback, and, when enabled, `PrepareV2` (render-res
  depth/motion vectors, jitter, camera planes/basis) on the render encoder. The
  swapchain calls the callback at present; the app never dispatches
  `ffxDispatchDescFrameGeneration` itself.
- `present_counters()` reports rendered frames vs real swapchain presents
  (`GetLastPresentCount` / `getLastPresentCountFFXAPI`).
- `SOLARIK_FSR_FG_SWAPCHAIN=0` keeps the plain swapchain and reports FSR FG
  unsupported. `SOLARIK_FSR_FG_DEBUG_CHECKS=1` creates the context with
  `ENABLE_DEBUG_CHECKING`. Provider errors/warnings go to tracing target
  `fidelityfx`; debug-level logs carry periodic rendered/presented/generated/failed
  counts.
- Not yet: HUD-less color or a UI resource, so UI is interpolated with the scene.

## Engine attach

Enable `fsr` on the `bevy_solarik` dependency. `SolarikLightingPlugin` then
registers `fsr::init_fsr` at `RenderStartup`, which loads the optional provider
into the `FsrState` resource and queues the compose pipeline. Each view gets a
`ViewFsr` (upscaled output texture + persistent native context) through
`prepare.rs`, and `node.rs` calls `fsr::upscale()` after the NRD/resolve stage.

The camera-facing API mirrors `bevy_anti_alias::dlss::Dlss`:

```rust
use bevy_solarik::realtime::{FsrQualityMode, SolarikLighting};

// Opt in per camera; defaults to NativeAA (1:1 temporal AA).
lighting.fsr = true;
lighting.fsr_quality = FsrQualityMode::Performance;
lighting.fsr_sharpness = 0.0;

// Drive the same camera components DLSS uses:
let render = lighting.fsr_quality.render_resolution([display_w, display_h]);
let jitter = lighting.fsr_quality.suggested_jitter(frame_index, display_w);
let mip_bias = lighting.fsr_quality.suggested_mip_bias(display_w);
// MainPassResolutionOverride = render; TemporalJitter { offset: jitter.into() };
// MipBias(mip_bias); reset FSR history after a camera cut or resolution change.
```

The default hook runs FSR **NativeAA** at the view's current resolution (FSR
reads the resolved HDR target, writes `ViewFsr::output`, and the compose pass
copies it back). Scaled presets require the application to lower the camera
render resolution and size the output texture to display resolution, exactly as
it does for DLSS Super Resolution; `FsrQualityMode` supplies the numbers. The
`fsr.wesl` compose pass already scales between the two sizes.

`solarik_fsr_wgpu::Context` also exposes `ffxQuery` helpers for ratio, render
resolution and jitter. These are issued on a live context: SDK 1.1.x providers
dereference the context handle for upscaler query descriptors, so null-context
(global) queries are deliberately not offered. `QualityMode` provides the same
numbers from the documented ratios without needing a GPU device.

## Native artifact pattern

A common convention for pinned native modules is `native/<target>/<vendor>/`,
tracked with Git LFS, with a workspace-relative root in `.cargo/config.toml`,
LFS-pointer validation and byte-identical deployment beside the built
executable. This repository mirrors that convention for FSR through
`build_support/native.rs`, with one deliberate difference: because the provider
is dynamically loaded, a missing or unresolved artifact is a **warning**, not a
build failure. `native/artifacts.json` is a manifest template — no AMD binary is
committed.

## Application integration

A consuming application that wants FSR at runtime needs only to:

1. Enable the `fsr` feature on its `bevy_solarik` dependency.
2. Provide the provider: set `FSR_DLL` / `FSR_RUNTIME_DIR`, or populate
   `FSR_NATIVE_LIBS/<TARGET>/ffx` (in the consuming app's private Git LFS tree)
   and let the build script deploy it. Record sizes and SHA-256 in
   `native/artifacts.json` and retain the SDK license. The public fork branch
   stays pure source — GitHub forbids new LFS objects on public forks.
3. Set `SolarikLighting::fsr` (plus `fsr_quality` / `fsr_sharpness`) on its
   camera, apply `TemporalJitter`, `MipBias` and the render-resolution override
   from `FsrQualityMode`, and fall back when `FsrState::library` is `None`.

No application-specific code lives in this feature; it is entirely generic and
can be upstreamed on its own.

## Validation and limits

- `cargo check -p bevy_solarik --features fsr` and
  `cargo test -p solarik-fsr-wgpu` are CPU-only and open no renderer.
- `crates/fsr-wgpu/src/native.rs` asserts the pinned 64-bit struct sizes;
  regenerate `src/abi.h` and the bindings together when SDK headers change.
- `cargo run -p solarik-fsr-wgpu --example fsr_probe` verifies provider loading
  at runtime. With the public SDK 1.1.4 Vulkan DLL (`amd_fidelityfx_vk.dll`,
  9,332,432 bytes) it reports `FSR provider loaded`; without any DLL it reports
  unavailability and exits successfully. The DLL is public, MIT and needs no
  sign-in.
- The whole FfxApi call chain (create/dispatch/query/destroy, descriptor
  chaining and `pNext` retargeting) is exercised in-process against a stub
  provider with the exact C ABI signatures — no DLL or GPU required. This now
  also covers `effect.rs`'s `EffectContext` for the RR denoiser, radiance cache
  and frame generation: create → query → dispatch (with header-kind validation)
  → destroy, including error propagation and dimension rejection.

### Vulkan device requirements (remaining GPU work)

`ffxCreateContext` needs the application's `VkDevice` to be created with the
FFX Vulkan backend's required device extensions/features, exactly as
`dlss_wgpu::register_device_extensions` does for NGX. This is an application
device-creation concern, not something a renderer library can register after
the fact. Measured with the real signed 1.1.4 DLL on an RTX 4090 (wgpu 30
Vulkan device, all non-experimental features enabled):

- `Library::load()` resolves all five exports successfully.
- The v1.1.4 backend descriptor (`0x00000003`) is recognized, but
  `ffxCreateContext` access-violates while initializing the Vulkan backend on
  a device that has not enabled the FFX extensions.
- The other two discriminator values (`0x01000003`, `0x02000003`) return clean
  `FFX_API_RETURN_ERROR` (1), confirming the descriptor layout and chain are
  correct and that the crash is device setup, not a bindings bug.

### Registration is now wired (CPU-complete)

The device-extension registration is implemented, not just documented. Feature
`fsr_device_init` (which also enables `bevy_render/raw_vulkan_init`) exposes
`bevy_solarik::fsr_device_init::install_fsr_device_extensions(app)` and the
`FsrDeviceInitPlugin`. The application calls `install(..)` before `RenderPlugin`
builds the device; it contributes a `RawVulkanInitSettings` create-device
callback through `get_resource_or_init`, composing with the DLSS plugin's own
callbacks.

The callback is **capability-filtered**: `solarik-fsr-wgpu` enumerates the
physical device's real extensions via `vkEnumerateDeviceExtensionProperties`
(`register_device_extensions_for_adapter`) and appends only the FFX-required
extensions the device reports as supported (`register_device_extensions` /
`supported_subset`, pure and unit-tested). It never requests an unsupported
extension, so `vkCreateDevice` stays safe on every GPU; it is additive and
idempotent. `unsafe` is confined to the FSR crate's `vulkan` module and the
fork's narrow callback registration — the application writes no unsafe code.

What still needs a hardware playtest: confirming `ffxCreateContext`/`ffxDispatch`
on real `VkImage`s against the pinned signed FFX 2.4.0 DLL, and NativeAA
compositing / scaled-resolution render-target image review on Windows and
Linux, as NRD's validation did. Because FSR is opt-in
(`SolarikLighting::fsr = false` by default), an application that has not
enabled the feature is unaffected. The exact extension-name set is the FFX
SDK's documented Vulkan requirements and should be re-confirmed against the
shipped provider DLL on hardware (SDK generation/effect mix can change them).

- FSR is an upscaler, not a ray-reconstruction denoiser: NRD/DLSS RR remain the
  lighting denoisers, and ReSTIR stays active. FSR runs after their resolve.

## Licensing

The Rust bindings are MIT OR Apache-2.0, as is the rest of this fork. The AMD
FidelityFX SDK is MIT; distributions retain
`native/licenses/AMD-FidelityFX-SDK-LICENSE.txt` and the SDK's required notices.
This license does not relicense NVIDIA's DLSS/NRD SDK portions, which the
consuming application continues to own.
