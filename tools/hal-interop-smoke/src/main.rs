use metal_rust::{Device as FacadeDevice, Drawable as FacadeDrawable, Texture as FacadeTexture};
use metal_rust_ffi::{
    Device, Layer, Origin, PixelFormat, Region, ResourceOptions, Size, Texture, TextureDescriptor,
    TextureUsage,
};
use objc2::Message;
use objc2_metal::{MTLDevice as _, MTLTexture as _, MTLTextureType};
use objc2_quartz_core::CAMetalDrawable as _;
use std::time::Duration;
use wgpu_hal::metal::{Device as HalMetalDevice, Queue as HalMetalQueue};
use wgpu_hal::{
    CommandEncoder as HalCommandEncoderApi, CommandEncoderDescriptor, CopyExtent,
    Device as HalDeviceApi, FormatAspects, Queue as HalQueueApi, StateTransition, TextureBarrier,
    TextureCopy, TextureCopyBase,
};

static_assertions::assert_not_impl_any!(Device: Send, Sync);
static_assertions::assert_not_impl_any!(Texture: Send, Sync);
static_assertions::assert_not_impl_any!(metal_rust_ffi::Drawable: Send, Sync);
static_assertions::assert_not_impl_any!(FacadeDevice: Send, Sync);
static_assertions::assert_not_impl_any!(FacadeTexture: Send, Sync);
static_assertions::assert_not_impl_any!(FacadeDrawable: Send, Sync);

const WIDTH: usize = 4;
const HEIGHT: usize = 4;
const BYTES_PER_PIXEL: usize = 4;

type SmokeResult<T> = Result<T, String>;

fn metal_result<T>(result: Result<T, metal_rust_ffi::Error>) -> SmokeResult<T> {
    result.map_err(|error| {
        format!(
            "{} (domain: {:?}, code: {:?})",
            error.message, error.domain, error.code
        )
    })
}

fn hal_result<T, E: std::fmt::Display>(result: Result<T, E>) -> SmokeResult<T> {
    result.map_err(|error| error.to_string())
}

fn texture(device: &Device) -> SmokeResult<Texture> {
    let descriptor = metal_result(TextureDescriptor::new_2d(
        PixelFormat::RGBA8_UNORM,
        WIDTH,
        HEIGHT,
        ResourceOptions::SHARED,
        TextureUsage::SHADER_READ,
    ))?;
    metal_result(device.new_texture(&descriptor))
}

fn run_interop_smoke() -> SmokeResult<()> {
    let device =
        Device::system_default().ok_or_else(|| "Metal has no system default device".to_string())?;
    let metal_queue = metal_result(device.new_command_queue(None))?;
    let queue_device = metal_queue.device();
    // SAFETY: both borrowed objects remain owned for this comparison; this
    // only checks that the queue came from the device used by the smoke test.
    let same_queue_device =
        unsafe { std::ptr::eq(device.as_mtl_device(), queue_device.as_mtl_device()) };
    assert!(
        same_queue_device,
        "Metal queue belongs to a different device"
    );

    let source = texture(&device)?;
    let destination = texture(&device)?;
    let pixel = [17_u8, 61, 123, 255];
    let expected: Vec<u8> = pixel.repeat(WIDTH * HEIGHT);
    let upload = metal_result(device.new_buffer(expected.len(), ResourceOptions::SHARED))?;
    metal_result(upload.write(0, &expected))?;

    // Metal-Rust's queue A uploads and initializes the source texture. The
    // CPU wait is the explicit producer/consumer hand-off to the HAL queue.
    let mut metal_command = metal_result(metal_queue.command_buffer())?;
    let metal_blit = metal_result(metal_command.blit_encoder())?;
    metal_result(metal_blit.copy_buffer_to_texture(
        &upload,
        0,
        WIDTH * BYTES_PER_PIXEL,
        WIDTH * HEIGHT * BYTES_PER_PIXEL,
        Size::new(WIDTH, HEIGHT, 1),
        &source,
        0,
        0,
        Origin::new(0, 0, 0),
    ))?;
    metal_blit.end_encoding();
    metal_result(metal_command.commit().wait())?;

    // SAFETY: the retained device is the same MTLDevice that created both
    // textures and the Metal-Rust queue. The HAL device and all imported
    // resources below use this one native device.
    let raw_device = unsafe { device.as_mtl_device() }.retain();
    let hal_device =
        unsafe { HalMetalDevice::device_from_raw(
            raw_device,
            wgpu_types::Features::empty(),
            &wgpu_types::Limits::defaults(),
        ) };
    // SAFETY: the raw command queue is created by the same MTLDevice retained
    // by `hal_device`; timestamp queries are not used in this test.
    let raw_hal_queue = unsafe { device.as_mtl_device() }
        .newCommandQueue()
        .ok_or_else(|| "Metal could not create the independent HAL command queue".to_string())?;
    let hal_queue = unsafe { HalMetalQueue::queue_from_raw(raw_hal_queue, 1.0) };
    assert!(
        std::ptr::eq(hal_device.raw_device().as_ref(), unsafe {
            device.as_mtl_device()
        }),
        "HAL device changed the native MTLDevice identity"
    );

    // SAFETY: each retained texture is the exact 4x4, one-layer, one-mip
    // RGBA8 2D texture created by `device` above; the imported HAL device is
    // backed by that same device. The source was initialized and its producer
    // command buffer completed before the import/use.
    // SAFETY: the wrapper still owns this exact texture; retaining the borrowed
    // Objective-C object gives HAL an independent +1 reference.
    let raw_source_texture = unsafe { source.as_mtl_texture() }.retain();
    let hal_source = unsafe {
        HalMetalDevice::texture_from_raw(
            raw_source_texture,
            wgpu_types::TextureFormat::Rgba8Unorm,
            MTLTextureType::Type2D,
            1,
            1,
            CopyExtent {
                width: WIDTH as u32,
                height: HEIGHT as u32,
                depth: 1,
            },
            None,
        )
    };
    // SAFETY: same creation and descriptor invariants as the source texture;
    // the HAL copy fully initializes this destination before Metal-Rust reads it.
    // SAFETY: the wrapper still owns this exact texture; retaining the borrowed
    // Objective-C object gives HAL an independent +1 reference.
    let raw_destination_texture = unsafe { destination.as_mtl_texture() }.retain();
    let hal_destination = unsafe {
        HalMetalDevice::texture_from_raw(
            raw_destination_texture,
            wgpu_types::TextureFormat::Rgba8Unorm,
            MTLTextureType::Type2D,
            1,
            1,
            CopyExtent {
                width: WIDTH as u32,
                height: HEIGHT as u32,
                depth: 1,
            },
            None,
        )
    };

    // These hooks pair the imported objects with the HAL device's resource
    // accounting; destroy_texture is called after the HAL fence completes.
    unsafe {
        HalDeviceApi::add_raw_texture(&hal_device, &hal_source);
        HalDeviceApi::add_raw_texture(&hal_device, &hal_destination);
    }

    // SAFETY: the encoder is created from `hal_device` and `hal_queue`, which
    // share the same MTLDevice. Both texture descriptors match their native
    // allocations, and the source data is initialized.
    let mut hal_encoder = unsafe {
        HalDeviceApi::create_command_encoder(
            &hal_device,
            &CommandEncoderDescriptor {
                label: Some("metal-rust HAL interop smoke"),
                queue: &hal_queue,
            },
        )
    }
    .map_err(|error| error.to_string())?;
    hal_result(unsafe {
        HalCommandEncoderApi::begin_encoding(&mut hal_encoder, Some("copy imported texture"))
    })?;
    let source_base = TextureCopyBase {
        mip_level: 0,
        array_layer: 0,
        origin: wgpu_types::Origin3d::ZERO,
        aspect: FormatAspects::COLOR,
    };
    let destination_base = source_base.clone();
    // SAFETY: these transitions describe the imported one-mip, one-layer
    // textures exactly. The source was initialized by completed Metal work;
    // the destination is fully overwritten by this copy.
    unsafe {
        HalCommandEncoderApi::transition_textures(
            &mut hal_encoder,
            [
                TextureBarrier {
                    texture: &hal_source,
                    range: wgpu_types::ImageSubresourceRange::default(),
                    queue_family_ownership_transfer: None,
                    usage: StateTransition {
                        // Metal-Rust initialized this through another queue,
                        // so its prior HAL usage is unknown.
                        from: wgpu_types::TextureUses::UNKNOWN,
                        to: wgpu_types::TextureUses::COPY_SRC,
                    },
                },
                TextureBarrier {
                    texture: &hal_destination,
                    range: wgpu_types::ImageSubresourceRange::default(),
                    queue_family_ownership_transfer: None,
                    usage: StateTransition {
                        from: wgpu_types::TextureUses::UNINITIALIZED,
                        to: wgpu_types::TextureUses::COPY_DST,
                    },
                },
            ]
            .into_iter(),
        );
    }
    // SAFETY: the source and destination are imported on this HAL device, the
    // full single-layer RGBA8 extents fit both 4x4 textures, and the source
    // and destination use states were transitioned immediately above.
    unsafe {
        HalCommandEncoderApi::copy_texture_to_texture(
            &mut hal_encoder,
            &hal_source,
            wgpu_types::TextureUses::COPY_SRC,
            &hal_destination,
            std::iter::once(TextureCopy {
                src_base: source_base,
                dst_base: destination_base,
                size: CopyExtent {
                    width: WIDTH as u32,
                    height: HEIGHT as u32,
                    depth: 1,
                },
            }),
        );
    }
    // SAFETY: the encoder is in the recording state established above.
    let hal_command = hal_result(unsafe { HalCommandEncoderApi::end_encoding(&mut hal_encoder) })?;
    // SAFETY: this command buffer was created by the encoder for `hal_device`
    // and the associated `hal_queue`; all resources remain alive through wait.
    let mut hal_fence = hal_result(unsafe { HalDeviceApi::create_fence(&hal_device) })?;
    hal_result(unsafe {
        HalQueueApi::submit(&hal_queue, &[&hal_command], &[], (&mut hal_fence, 1))
    })?;
    // SAFETY: value 1 was signaled by the immediately preceding submission;
    // the fence remains alive until the wait and resource destruction finish.
    let completed = hal_result(unsafe {
        HalDeviceApi::wait(&hal_device, &hal_fence, 1, Some(Duration::from_secs(10)))
    })?;
    assert!(
        completed,
        "HAL fence timed out waiting for the texture copy"
    );

    // A is reused only after HAL queue B's fence confirms that its read is done.
    let mut readback_command = metal_result(metal_queue.command_buffer())?;
    let readback_blit = metal_result(readback_command.blit_encoder())?;
    let readback = metal_result(readback_blit.read_texture(
        &destination,
        Region::new(Origin::new(0, 0, 0), Size::new(WIDTH, HEIGHT, 1)),
    ))?;
    readback_blit.end_encoding();
    let completed = metal_result(readback_command.commit().wait())?;
    let readback_bytes = metal_result(completed.resolve_texture(readback))?;
    for row in 0..HEIGHT {
        let start = row * readback_bytes.bytes_per_row;
        let end = start + WIDTH * BYTES_PER_PIXEL;
        let expected_start = row * WIDTH * BYTES_PER_PIXEL;
        let expected_end = expected_start + WIDTH * BYTES_PER_PIXEL;
        assert_eq!(
            &readback_bytes.bytes[start..end],
            &expected[expected_start..expected_end],
            "HAL texture copy changed row {row}"
        );
    }

    unsafe {
        HalDeviceApi::destroy_texture(&hal_device, hal_source);
        HalDeviceApi::destroy_texture(&hal_device, hal_destination);
        HalDeviceApi::destroy_fence(&hal_device, hal_fence);
    }
    println!("Metal-Rust → wgpu-hal → Metal-Rust RGBA8 copy passed; all 16 pixels matched");
    Ok(())
}

fn run_drawable_smoke() -> SmokeResult<()> {
    let device =
        Device::system_default().ok_or_else(|| "Metal has no system default device".to_string())?;
    let layer = metal_result(Layer::with_device(&device))?;
    metal_result(layer.set_drawable_size(16.0, 16.0))?;
    let drawable = metal_result(layer.next_drawable())?;
    let wrapped_texture = drawable.texture();
    // SAFETY: this function runs synchronously on the process main thread;
    // the drawable remains owned by `drawable`, and the one acquired frame is
    // presented exactly once by the command buffer below.
    let native_texture = unsafe { drawable.as_cametal_drawable() }.texture();
    assert_eq!(native_texture.width(), wrapped_texture.width());
    assert_eq!(native_texture.height(), wrapped_texture.height());
    assert_eq!((native_texture.width(), native_texture.height()), (16, 16));

    let queue = metal_result(device.new_command_queue(None))?;
    let mut command = metal_result(queue.command_buffer())?;
    command.present_drawable(&drawable);
    metal_result(command.commit().wait())?;
    println!("main-thread CAMetalDrawable access and single presentation passed");
    Ok(())
}

fn main() -> SmokeResult<()> {
    run_interop_smoke()?;
    if std::env::var_os("METAL_RUST_TEST_DRAWABLE").is_some() {
        run_drawable_smoke()?;
    }
    Ok(())
}
