#![forbid(unsafe_code)]

use metal_rust::metal4::RenderPassDescriptor;
use metal_rust::{ClearColor, Device, Layer, PixelFormat};
use raw_window_handle::HasWindowHandle;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

const WINDOW_TITLE: &str = "Metal 4 presentation verification";

fn display_sync_override() -> Option<bool> {
    if std::env::args().any(|argument| argument == "--display-sync-on") {
        Some(true)
    } else if std::env::args().any(|argument| argument == "--display-sync-off") {
        Some(false)
    } else {
        None
    }
}

enum UserEvent {
    Presented {
        id: usize,
        time: Result<f64, String>,
    },
    CaptureWindow,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Window>,
    layer: Option<Layer>,
    render_pending: bool,
    deadline: Instant,
    presented_callbacks: usize,
    last_presented_time: Option<f64>,
}

impl App {
    fn attach(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let window = self.window.as_ref().ok_or("window missing")?;
        let device = Device::system_default().ok_or("no Metal device")?;
        let configured_layer = Layer::with_device(&device)?;
        if configured_layer.device().is_none() {
            return Err("CAMetalLayer::with_device did not retain the rendering device".into());
        }
        configured_layer.set_pixel_format(PixelFormat::BGRA8_UNORM);
        if configured_layer.pixel_format() != PixelFormat::BGRA8_UNORM {
            return Err("CAMetalLayer::with_device pixel-format round trip failed".into());
        }
        println!("main-thread CAMetalLayer::with_device and pixel-format round trip passed");
        drop(configured_layer);
        let layer = Layer::new()?;
        if layer.device().is_some() {
            return Err("new CAMetalLayer unexpectedly has a Metal device".into());
        }
        layer.set_pixel_format(PixelFormat::BGRA8_UNORM);
        if let Some(value) = display_sync_override() {
            layer.set_display_sync_enabled(value);
        }
        println!("Metal-Rust CAMetalLayer displaySyncEnabled={}", layer.display_sync_enabled());
        println!("main-thread CAMetalLayer::new and pixel-format configuration passed");
        layer.set_device(Some(&device));
        layer.set_drawable_size(640.0, 480.0)?;
        layer.attach_to_window(window.window_handle()?)?;
        self.layer = Some(layer);
        self.render_pending = true;
        Ok(())
    }

    fn render(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let layer = self.layer.as_ref().ok_or("layer missing")?;
        let device = layer.device().ok_or("device missing")?;
        let queue = device.new_mtl4_command_queue()?;
        queue.add_residency_set(&layer.residency_set()?)?;
        let drawable = layer.next_drawable()?;
        let drawable_id = drawable.drawable_id()?;
        let proxy = self.proxy.clone();
        drawable.on_presented(move |drawable| {
            let time = drawable.presented_time().map_err(|error| error.to_string());
            let _ = proxy.send_event(UserEvent::Presented {
                id: drawable_id,
                time,
            });
        })?;

        let pass = RenderPassDescriptor::new()?;
        pass.set_color_attachment(0, &drawable.texture(), ClearColor::new(0.1, 0.6, 0.3, 1.0))?;
        let allocator = device.new_mtl4_command_allocator()?;
        let mut command = device.new_mtl4_command_buffer()?.begin(&allocator, None)?;
        command.render_encoder(&pass, None)?.end()?;

        // Metal 4 contract: submit all work targeting the drawable, signal it,
        // then request presentation. `wait_for_drawable` is for later GPU work
        // that must wait until the display releases this drawable.
        let submitted = queue.submit(vec![command.end()?], None)?;
        queue.signal_drawable(&drawable)?;
        drawable.present()?;
        submitted.wait()?;
        self.render_pending = false;
        Ok(())
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(WINDOW_TITLE)
            .with_inner_size(LogicalSize::new(640.0, 480.0));
        match event_loop.create_window(attrs) {
            Ok(window) => {
                window.set_visible(true);
                window.focus_window();
                self.window = Some(window);
            }
            Err(error) => {
                eprintln!("window creation failed: {error}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Presented { id, time: Ok(time) } => {
                self.presented_callbacks += 1;
                println!("presented callback id={id} time={time:.9}");
                if time.is_finite() && time > 0.0 {
                    self.last_presented_time = Some(time);
                }
            }
            UserEvent::Presented {
                id,
                time: Err(error),
            } => {
                eprintln!("presented callback failed: {error}");
                eprintln!("drawable id={id}");
            }
            UserEvent::CaptureWindow => {
                if let Err(error) = std::process::Command::new("/usr/bin/swift")
                    .args([
                        "tools/metal4-window-smoke/CaptureWindow.swift",
                        WINDOW_TITLE,
                        "/tmp/metal4-window-smoke.png",
                    ])
                    .status()
                {
                    eprintln!("window capture helper failed: {error}");
                }
                event_loop.exit();
            }
        }
        if Instant::now() >= self.deadline {
            event_loop.exit();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(layer) = &self.layer {
                    let _ = layer.set_drawable_size(f64::from(size.width), f64::from(size.height));
                    self.render_pending = true;
                }
            }
            WindowEvent::RedrawRequested => {
                if self.layer.is_none()
                    && let Err(error) = self.attach()
                {
                    eprintln!("presentation setup failed: {error}");
                    event_loop.exit();
                    return;
                }
                self.render_pending = true;
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if Instant::now() >= self.deadline {
            event_loop.exit();
            return;
        }
        if self.render_pending {
            if let Err(error) = self.render() {
                eprintln!("render failed: {error}");
                event_loop.exit();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(100),
            ));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.deadline));
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let mut app = App {
        proxy: event_loop.create_proxy(),
        window: None,
        layer: None,
        render_pending: false,
        deadline: Instant::now() + Duration::from_secs(10),
        presented_callbacks: 0,
        last_presented_time: None,
    };
    let proxy = app.proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        let _ = proxy.send_event(UserEvent::CaptureWindow);
    });
    event_loop.run_app(&mut app)?;
    if app.last_presented_time.is_none() {
        return Err(format!(
            "window drawable presented callback reported zero in {} callbacks",
            app.presented_callbacks
        )
        .into());
    }
    Ok(())
}
