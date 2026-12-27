//! Prototype W1: a nested Wayland compositor without any OpenGL.
//!
//! Smithay's own nested backends need EGL or DRI3. This one renders with Pixman
//! into ordinary memory and copies only the damaged parts into an X11 window.
//! See `prototypes/README.md` for what is missing.

mod wayland;
mod x11;

use std::error::Error;
use std::time::{Duration, Instant};

use pixman::Image;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{Bind, Offscreen};
use smithay::desktop::space::render_output;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{self, EventLoop, Interest, LoopHandle, PostAction};
use smithay::utils::Transform;

use crate::wayland::Wayland;
use crate::x11::{HostEvent, HostWindow};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const FRAME: Duration = Duration::from_nanos(16_666_667);
const BACKGROUND: [f32; 4] = [0.094, 0.094, 0.094, 1.0]; // #181818

struct App {
    wayland: Wayland,
    host: HostWindow,
    output: Output,
    renderer: PixmanRenderer,
    buffer: Image<'static, 'static>,
    /// Whether `buffer` still holds the previous frame.
    buffer_valid: bool,
    damage: OutputDamageTracker,
    timer: LoopHandle<'static, App>,
    timer_armed: bool,
    last_frame: Option<Instant>,
    running: bool,
}

fn mode((width, height): (u16, u16)) -> Mode {
    Mode {
        size: (i32::from(width), i32::from(height)).into(),
        refresh: 60_000,
    }
}

fn new_buffer(
    renderer: &mut PixmanRenderer,
    (width, height): (u16, u16),
) -> Result<Image<'static, 'static>> {
    let size = (i32::from(width), i32::from(height)).into();
    Ok(renderer.create_buffer(Fourcc::Xrgb8888, size)?)
}

fn main() -> Result<()> {
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    let host = HostWindow::open(1000, 700)?;
    let x11_fd = host.fd()?;

    let output = Output::new(
        "nested".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "OnerOS".into(),
            model: "W1".into(),
        },
    );
    output.change_current_state(
        Some(mode(host.size())),
        Some(Transform::Normal),
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode(host.size()));

    let (wayland, socket) = Wayland::new(&event_loop.handle(), &output)?;
    let mut renderer = PixmanRenderer::new()?;
    let mut app = App {
        buffer: new_buffer(&mut renderer, host.size())?,
        buffer_valid: false,
        damage: OutputDamageTracker::from_output(&output),
        timer: event_loop.handle(),
        timer_armed: false,
        last_frame: None,
        running: true,
        wayland,
        host,
        output,
        renderer,
    };

    // Only wakes the loop; `after_dispatch` reads the events. x11rb may already
    // have buffered some, which this descriptor would never report.
    event_loop.handle().insert_source(
        Generic::new(x11_fd, Interest::READ, calloop::Mode::Level),
        |_, _, app: &mut App| {
            app.drain_host()?;
            Ok(PostAction::Continue)
        },
    )?;

    println!("w1: ready on {}", socket.to_string_lossy());
    let signal = event_loop.get_signal();
    let mut failure = None;
    event_loop.run(None, &mut app, |app| {
        if let Err(error) = app.after_dispatch() {
            failure = Some(error);
            app.running = false;
        }
        if !app.running {
            signal.stop();
        }
    })?;
    failure.map_or(Ok(()), Err)
}

impl App {
    fn drain_host(&mut self) -> std::io::Result<()> {
        for event in self.host.poll().map_err(std::io::Error::other)? {
            match event {
                HostEvent::Closed => self.running = false,
                HostEvent::Resized => {
                    let size = self.host.size();
                    self.buffer = new_buffer(&mut self.renderer, size)
                        .map_err(|e| std::io::Error::other(e.to_string()))?;
                    self.buffer_valid = false;
                    self.output
                        .change_current_state(Some(mode(size)), None, None, None);
                    self.wayland.dirty = true;
                }
                HostEvent::Exposed(area) => {
                    if self.buffer_valid {
                        self.host
                            .present(&self.buffer, &[area])
                            .map_err(std::io::Error::other)?;
                    }
                }
                HostEvent::Input(input) => self.wayland.input(input),
            }
        }
        Ok(())
    }

    /// Draw if something changed, at most once per frame interval. With nothing
    /// changed no timer is armed, and the process sleeps.
    fn after_dispatch(&mut self) -> Result<()> {
        self.drain_host()?;
        self.dispatch_input();
        if self.wayland.dirty && !self.timer_armed {
            let wait = self
                .last_frame
                .map_or(Duration::ZERO, |t| FRAME.saturating_sub(t.elapsed()));
            if wait.is_zero() {
                self.render()?;
            } else {
                self.timer_armed = true;
                self.timer
                    .insert_source(Timer::from_duration(wait), |_, _, app| {
                        app.timer_armed = false;
                        TimeoutAction::Drop
                    })
                    .map_err(|e| e.error)?;
            }
        }
        self.host.flush()?;
        self.wayland.flush();
        Ok(())
    }

    fn render(&mut self) -> Result<()> {
        self.wayland.dirty = false;
        self.last_frame = Some(Instant::now());
        let age = usize::from(self.buffer_valid);
        let damage = {
            let mut target = self.renderer.bind(&mut self.buffer)?;
            let result = render_output::<_, WaylandSurfaceRenderElement<PixmanRenderer>, _, _>(
                &self.output,
                &mut self.renderer,
                &mut target,
                1.0,
                age,
                [&self.wayland.space],
                &[],
                &mut self.damage,
                BACKGROUND,
            )?;
            result.damage.cloned()
        };
        self.buffer_valid = true;
        if let Some(damage) = damage {
            self.host.present(&self.buffer, &damage)?;
        }
        self.wayland.frame_done(&self.output);
        Ok(())
    }
}
