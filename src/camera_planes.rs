//! Depth convention and camera planes of a Bevy projection, for temporal providers that
//! reconstruct view-space depth (`FidelityFX` upscaling and frame generation, Streamline).
use bevy_math::Mat4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CameraPlanes {
    /// `FidelityFX` depth flags. The upscaler and frame-generation contexts share the bits.
    pub depth_flags: u32,
    pub near: f32,
    pub far: f32,
    /// Vertical field of view in radians.
    pub fov_y: f32,
}

/// Bevy perspective cameras use reversed, infinite-far depth
/// (`w_axis = (0, 0, near, 0)`); orthographic cameras use reversed finite depth
/// (`ndc_z = z / (far - near) + far / (far - near)`).
pub(crate) fn camera_planes(clip_from_view: Mat4) -> CameraPlanes {
    const DEPTH_INVERTED: u32 = 1 << 3;
    const DEPTH_INFINITE: u32 = 1 << 4;
    if clip_from_view.w_axis.w == 0.0 {
        let near = clip_from_view.w_axis.z;
        CameraPlanes {
            depth_flags: DEPTH_INVERTED | DEPTH_INFINITE,
            near,
            far: near * 1.0e6,
            fov_y: 2.0 * (1.0 / clip_from_view.y_axis.y).atan(),
        }
    } else {
        let scale = clip_from_view.z_axis.z;
        let far = clip_from_view.w_axis.z / scale;
        CameraPlanes {
            depth_flags: DEPTH_INVERTED,
            near: far - 1.0 / scale,
            far,
            fov_y: core::f32::consts::FRAC_PI_4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_math::proj::{orthographic, perspective_infinite_reverse};

    #[test]
    fn perspective_cameras_use_inverted_infinite_depth() {
        let fov = 0.9_f32;
        let camera = camera_planes(perspective_infinite_reverse(fov, 16.0 / 9.0, 0.1));
        assert_eq!(camera.depth_flags, (1 << 3) | (1 << 4));
        assert!((camera.near - 0.1).abs() < 1e-6);
        assert!((camera.fov_y - fov).abs() < 1e-5);
    }

    #[test]
    fn orthographic_cameras_recover_reversed_finite_planes() {
        let camera = camera_planes(orthographic(-8.0, 8.0, -4.5, 4.5, 500.0, 0.5));
        assert_eq!(camera.depth_flags, 1 << 3);
        assert!((camera.near - 0.5).abs() < 1e-3);
        assert!((camera.far - 500.0).abs() < 1e-2);
    }
}
