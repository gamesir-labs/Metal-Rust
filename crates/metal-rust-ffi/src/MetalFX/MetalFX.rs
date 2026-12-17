//! Audited MetalFX Objective-C boundary.

/// Loads the system framework before querying its dynamically registered classes.
/// A missing framework remains an ordinary availability result on older systems.
pub(crate) fn ensure_loaded() -> bool {
    static LOADED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOADED.get_or_init(|| {
        let path =
            objc2_foundation::NSString::from_str("/System/Library/Frameworks/MetalFX.framework");
        let Some(bundle) = objc2_foundation::NSBundle::bundleWithPath(&path) else {
            return false;
        };
        // SAFETY: This fixed path is Apple's system framework. The process never
        // unloads it, so classes and methods cannot outlive their executable code.
        unsafe { bundle.load() }
    })
}

#[path = "MetalFXMatrix.rs"]
pub(crate) mod matrix;
#[path = "MTLFXSpatialScaler.rs"]
mod mtl_fx_spatial_scaler;
#[path = "MTLFXTemporalScaler.rs"]
mod mtl_fx_temporal_scaler;
#[path = "MTLFXTypes.rs"]
mod mtl_fx_types;

pub use mtl_fx_spatial_scaler::{SpatialScaler, SpatialScalerDescriptor};
pub use mtl_fx_temporal_scaler::{TemporalScaler, TemporalScalerDescriptor};
pub use mtl_fx_types::{Matrix4x4, MatrixValidationError, SpatialScalerColorProcessingMode};
