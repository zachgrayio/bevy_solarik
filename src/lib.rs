#![expect(missing_docs, reason = "Not all docs are written yet, see #3492.")]

//! Ray-traced lighting for Bevy: a fork of `bevy_solari` 0.19.1 with a sky term,
//! alpha-tested and light-transparent geometry, and a reference pathtracer that
//! accumulates.
//!
//! See [`SolarikPlugins`] for more info.

extern crate alloc;

pub(crate) fn load_cloud_field(app: &mut bevy_app::App) {
    bevy_shader::load_shader_library!(app, "cloud_field.wesl");
}

pub mod atmosphere;
#[cfg(any(
    feature = "fsr",
    feature = "dlss_frame_generation",
    feature = "fsr_frame_generation"
))]
mod camera_planes;
pub mod capabilities;
pub mod coarse_appearance;
pub mod coarse_cache;
pub mod coarse_region;
pub mod coarse_scene;
pub mod coarse_spatial;
pub mod coarse_spatial_material;
pub mod coarse_spatial_scene;
pub mod coarse_transport;
pub mod depth_probe;
#[cfg(all(windows, feature = "dx12_ngx_init"))]
pub mod dx12_ngx_init;
pub mod filtered_canopy;
#[cfg(any(feature = "dlss_frame_generation", feature = "fsr_frame_generation"))]
pub mod frame_generation;
#[cfg(feature = "fsr_device_init")]
pub mod fsr_device_init;
pub mod gaussian;
mod graphics_session;
pub use graphics_session::run_app;
pub mod lommel;
pub mod material;
pub mod optics;
pub mod pathtracer;
pub mod point_sky;
pub mod publication;
pub mod radiance_sky;
pub mod realtime;
pub mod rings;
pub mod scene;
pub mod stellar_disks;
pub mod surface_detail;
pub mod thin_volume;

/// The solarik prelude.
///
/// This includes the most common types in this crate, re-exported for your convenience.
pub mod prelude {
    pub use super::SolarikPlugins;
    #[cfg(feature = "fsr")]
    pub use crate::realtime::{FsrQualityMode, FsrUpscaler, FsrUpscalerSupported};
    pub use crate::realtime::{SolariQuality, SolarikLighting};
    pub use crate::scene::{
        LightingHistoryPolicy, RaytracingAssembly3d, RaytracingAssemblyPart, RaytracingMesh3d,
        SolarikAlphaTesting, SolarikRaySettings, SolarikSkyLight,
    };
}

use crate::realtime::SolarikLightingPlugin;
use crate::scene::RaytracingScenePlugin;
use bevy_app::{PluginGroup, PluginGroupBuilder};
use bevy_render::settings::WgpuFeatures;

/// An experimental set of plugins for raytraced lighting.
///
/// This plugin group provides:
/// * [`SolarikLightingPlugin`] - Raytraced direct and indirect lighting.
/// * [`RaytracingScenePlugin`] - BLAS building, resource and lighting binding.
///
/// There's also:
/// * [`pathtracer::PathtracingPlugin`] - A non-realtime pathtracer for validation purposes (not added by default).
///
/// To get started, add this plugin to your app, and then add `RaytracingMesh3d` and `MeshMaterial3d::<StandardMaterial>` to your entities.
pub struct SolarikPlugins;

impl PluginGroup for SolarikPlugins {
    fn build(self) -> PluginGroupBuilder {
        let group = PluginGroupBuilder::start::<Self>()
            .add(RaytracingScenePlugin)
            .add(SolarikLightingPlugin);
        #[cfg(feature = "fsr")]
        let group = group.add(realtime::FsrUpscalerPlugin);
        group
    }
}

impl SolarikPlugins {
    /// [`WgpuFeatures`] required for these plugins to function.
    pub fn required_wgpu_features() -> WgpuFeatures {
        let features = WgpuFeatures::EXPERIMENTAL_RAY_QUERY
            | WgpuFeatures::BUFFER_BINDING_ARRAY
            | WgpuFeatures::TEXTURE_BINDING_ARRAY
            | WgpuFeatures::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
            | WgpuFeatures::PARTIALLY_BOUND_BINDING_ARRAY;
        #[cfg(feature = "nrd")]
        let features = features
            | WgpuFeatures::PASSTHROUGH_SHADERS
            | WgpuFeatures::TEXTURE_FORMAT_16BIT_NORM
            | WgpuFeatures::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
            | WgpuFeatures::FLOAT32_FILTERABLE;
        features
    }
}
