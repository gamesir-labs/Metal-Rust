//! Safe interfaces corresponding to Apple's Metal 4 FX namespace.

pub use crate::generated_facade::metal4_fx::*;

impl TemporalScaler {
    /// Returns this scaler as the MetalFX protocol accepted by frame interpolation descriptors.
    ///
    /// Metal 4 temporal scalers inherit `MTLFXFrameInterpolatableScaler`, so this
    /// view can be assigned to `FrameInterpolatorDescriptor::set_scaler`.
    #[must_use]
    pub fn as_frame_interpolatable_scaler(&self) -> crate::metal_fx::FrameInterpolatableScaler {
        let base = self.inner.as_temporal_scaler_base();
        crate::metal_fx::FrameInterpolatableScaler::from_ffi(base.as_frame_interpolatable_scaler())
    }
}
