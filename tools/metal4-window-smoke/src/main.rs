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

const EXPECTED_RGB: &str = "19,166,95"; // captured display color after sRGB conversion

enum UserEvent {
    Presented(Result<f64, String>),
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
        let layer = Layer::with_device(&device)?;
        layer.set_pixel_format(PixelFormat::BGRA8_UNORM);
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
        let proxy = self.proxy.clone();
        drawable.on_presented(move |drawable| {
            let result = drawable.presented_time().map_err(|error| error.to_string());
            let _ = proxy.send_event(UserEvent::Presented(result));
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
            .with_title("Metal 4 presentation verification")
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
            UserEvent::Presented(Ok(time)) => {
                self.presented_callbacks += 1;
                if time.is_finite() && time > 0.0 {
                    self.last_presented_time = Some(time);
                    println!("presented callback: {time:.6}");
                } else {
                    eprintln!("drawable callback says frame was skipped: time={time}");
                    self.render_pending = true;
                }
            }
            UserEvent::Presented(Err(error)) => {
                eprintln!("presented callback failed: {error}");
                self.render_pending = true;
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
                Instant::now() + Duration::from_millis(50),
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
    event_loop.run_app(&mut app)?;

    let screenshot = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-x", "/tmp/metal4-window-smoke.png"])
        .status()?;
    if !screenshot.success() {
        return Err("screencapture failed".into());
    }
    let pixel_check = std::process::Command::new("/usr/bin/swift")
        .args([
            "-e",
            "import AppKit; let i=NSImage(contentsOfFile:\"/tmp/metal4-window-smoke.png\")!; let r=NSBitmapImageRep(data:i.tiffRepresentation!)!; var n=0; for y in stride(from:0,to:r.pixelsHigh,by:5) { for x in stride(from:0,to:r.pixelsWide,by:5) { let c=r.colorAt(x:x,y:y)!.usingColorSpace(.deviceRGB)!; let a=Int((c.redComponent*255).rounded()), b=Int((c.greenComponent*255).rounded()), d=Int((c.blueComponent*255).rounded()); if abs(a-25)<14 && abs(b-166)<14 && abs(d-95)<14 { n += 1 } } }; print(\"matching display pixels=\\(n)\")",
        ])
        .output()?;
    let pixel_text = String::from_utf8_lossy(&pixel_check.stdout);
    print!("{pixel_text}");
    let visible_pixels = pixel_text
        .split("matching display pixels=")
        .nth(1)
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or_default();
    if visible_pixels < 100 {
        return Err(format!(
            "drawable content not found in screen capture: matching pixels={visible_pixels}"
        )
        .into());
    }
    println!("visible drawable content confirmed by screen capture");
    if app.last_presented_time.is_none() {
        return Err(format!(
            "drawable was visible, but presentedTime remained zero in {} callbacks; expected RGB near {EXPECTED_RGB}",
            app.presented_callbacks
        )
        .into());
    }
    Ok(())
}
