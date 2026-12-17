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

enum UserEvent {
    Presented(Result<f64, String>),
}
struct App {
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Window>,
    layer: Option<Layer>,
    drawable: Option<metal_rust::quartz_core::Drawable>,
    render_after: Option<Instant>,
    deadline: Instant,
    completed: bool,
}
impl App {
    fn attach(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let window = self.window.as_ref().ok_or("window missing")?;
        let device = Device::system_default().ok_or("no Metal device")?;
        let layer = Layer::with_device(&device)?;
        layer.set_pixel_format(PixelFormat::BGRA8_UNORM);
        let size = window.inner_size();
        layer.set_drawable_size(f64::from(size.width), f64::from(size.height))?;
        layer.attach_to_window(window.window_handle()?)?;
        self.layer = Some(layer);
        self.render_after = Some(Instant::now() + Duration::from_millis(500));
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
            let result = drawable.presented_time().map_err(|e| e.to_string());
            let _ = proxy.send_event(UserEvent::Presented(result));
        })?;
        let pass = RenderPassDescriptor::new()?;
        pass.set_color_attachment(0, &drawable.texture(), ClearColor::new(0.1, 0.6, 0.3, 1.0))?;
        let allocator = device.new_mtl4_command_allocator()?;
        let mut command = device.new_mtl4_command_buffer()?.begin(&allocator, None)?;
        command.render_encoder(&pass, None)?.end()?;
        queue.wait_for_drawable(&drawable)?;
        let submitted = queue.submit(vec![command.end()?], None)?;
        queue.signal_drawable(&drawable)?;
        drawable.present()?;
        submitted.wait()?;
        self.drawable = Some(drawable);
        self.render_after = None;
        Ok(())
    }
}
impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = Window::default_attributes()
                .with_title("Metal 4 presentation verification")
                .with_inner_size(LogicalSize::new(128.0, 128.0));
            match event_loop.create_window(attrs) {
                Ok(window) => {
                    window.set_visible(true);
                    window.focus_window();
                    window.request_redraw();
                    self.window = Some(window);
                }
                Err(error) => {
                    eprintln!("window creation failed: {error}");
                    event_loop.exit();
                }
            }
        }
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let UserEvent::Presented(result) = event;
        match result {
            Ok(time) if time.is_finite() && time > 0.0 => {
                println!("Metal 4 drawable presented on screen at host time {time:.6}");
                self.completed = true;
                event_loop.exit();
            }
            Ok(0.0) => {
                self.drawable = None;
                self.render_after = Some(Instant::now() + Duration::from_millis(100));
            }
            other => {
                eprintln!("invalid presentation callback: {other:?}");
                event_loop.exit();
            }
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
            WindowEvent::RedrawRequested if self.layer.is_none() => {
                if let Err(error) = self.attach() {
                    eprintln!("presentation setup failed: {error}");
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if Instant::now() >= self.deadline {
            eprintln!("presentation callback timed out");
            event_loop.exit();
        } else if let Some(time) = self.render_after {
            if Instant::now() >= time {
                if let Err(error) = self.render() {
                    eprintln!("render failed: {error}");
                    event_loop.exit();
                }
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(time));
            }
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
        drawable: None,
        render_after: None,
        deadline: Instant::now() + Duration::from_secs(10),
        completed: false,
    };
    event_loop.run_app(&mut app)?;
    if !app.completed {
        return Err("drawable was not confirmed on screen".into());
    }
    Ok(())
}
