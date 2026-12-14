// SPDX-License-Identifier: GPL-3.0-or-later
//! ZeroCart in a window on a desktop Linux (feature `desktop`): the same 320x170 screen, enlarged by a whole number so
//! that the pixels stay sharp, and the computer's keyboard. Replaces the framebuffer and evdev of the CardputerZero.

use crate::app::App;
use crate::gh0st;
use crate::helpsound::HelpSound;
use crate::input::{Key, Routed};
use crate::worker::Event as WorkerEvent;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};
use zerocart_ui::widgets::Painter;
use zerocart_ui::{Canvas, Fonts, SCREEN_H, SCREEN_W};

/// Size of the window when it opens, in screens.
const START_SCALE: i32 = 3;
const STEP: Duration = Duration::from_millis(40);

/// The application's key for a key of the computer, following its keyboard layout.
fn map_key(key: &WKey) -> Option<Key> {
    Some(match key {
        WKey::Named(n) => match n {
            NamedKey::Escape => Key::Esc,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Enter => Key::Enter,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Tab => Key::Tab,
            NamedKey::Space => Key::Char(' '),
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::F1 => Key::F1,
            NamedKey::F2 => Key::F2,
            NamedKey::F3 => Key::F3,
            NamedKey::F4 => Key::F4,
            _ => return None,
        },
        WKey::Character(s) => Key::Char(s.chars().next()?),
        _ => return None,
    })
}

/// The biggest whole scale that fits, and the top left corner that centres the screen.
fn layout(width: u32, height: u32) -> (u32, u32, u32) {
    let (w, h) = (SCREEN_W as u32, SCREEN_H as u32);
    let scale = (width / w).min(height / h).max(1);
    (scale, width.saturating_sub(w * scale) / 2, height.saturating_sub(h * scale) / 2)
}

type Surface = softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>;

struct Desktop {
    app: App,
    events: Receiver<WorkerEvent>,
    fonts: Fonts,
    canvas: Canvas,
    context: softbuffer::Context<OwnedDisplayHandle>,
    surface: Option<Surface>,
    /// Keys given by `--press`, sent one at a time when the application is idle (the last one first).
    script: Vec<Key>,
    error: Option<String>,
    music: HelpSound,
}

impl Desktop {
    fn redraw(&self) {
        if let Some(s) = &self.surface {
            s.window().request_redraw();
        }
    }

    fn present(&mut self) -> Result<(), softbuffer::SoftBufferError> {
        let Some(surface) = self.surface.as_mut() else { return Ok(()) };
        let size = surface.window().inner_size();
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return Ok(()) };
        let mut painter = Painter { canvas: &mut self.canvas, fonts: &self.fonts };
        self.app.render(&mut painter);
        surface.resize(width, height)?;
        let mut buffer = surface.buffer_mut()?;
        buffer.fill(0);
        let (scale, left, top) = layout(size.width, size.height);
        for y in 0..(SCREEN_H as u32 * scale).min(size.height - top) {
            let row = ((top + y) * size.width + left) as usize;
            for x in 0..(SCREEN_W as u32 * scale).min(size.width - left) {
                buffer[row + x as usize] = self.canvas.get((x / scale) as i32, (y / scale) as i32).unwrap_or(0);
            }
        }
        buffer.present()
    }
}

impl ApplicationHandler for Desktop {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("ZeroCart")
            .with_name("zerocart", "zerocart")
            .with_inner_size(LogicalSize::new(SCREEN_W * START_SCALE, SCREEN_H * START_SCALE));
        let surface = event_loop
            .create_window(attributes)
            .map_err(|e| e.to_string())
            .and_then(|w| softbuffer::Surface::new(&self.context, Rc::new(w)).map_err(|e| e.to_string()));
        match surface {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if event.state == ElementState::Pressed && !event.repeat => {
                if let Some(key) = map_key(&event.logical_key) {
                    self.app.on_routed(Routed::Down(key));
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.present() {
                    eprintln!("zerocart: window: {e}");
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        self.app.tick(now);
        if !self.app.busy() {
            if let Some(key) = self.script.pop() {
                self.app.on_routed(Routed::Down(key));
            }
        }
        loop {
            match self.events.try_recv() {
                Ok(e) => self.app.on_event(e),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.app.worker_lost();
                    break;
                }
            }
        }
        self.music.follow(&self.app, false);
        if !self.fonts.serves(self.app.lang) {
            if let Ok(f) = Fonts::load(self.app.lang) {
                self.fonts = f;
            }
        }
        if self.app.take_dirty() {
            self.redraw();
        }
        if self.app.want_quit || gh0st::quit_requested() {
            event_loop.exit();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(now + STEP));
    }
}

/// Runs the window until it is closed or the application quits.
pub fn run(app: App, events: Receiver<WorkerEvent>, fonts: Fonts, script: Vec<Key>) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| format!("no display: {e}"))?;
    let context = softbuffer::Context::new(event_loop.owned_display_handle()).map_err(|e| e.to_string())?;
    let mut desktop =
        Desktop { app, events, fonts, canvas: Canvas::new(SCREEN_W, SCREEN_H, 0), context, surface: None, script, error: None, music: HelpSound::default() };
    event_loop.run_app(&mut desktop).map_err(|e| e.to_string())?;
    desktop.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_is_scaled_by_a_whole_number_and_centred() {
        assert_eq!(layout(960, 510), (3, 0, 0));
        assert_eq!(layout(1000, 700), (3, 20, 95));
        assert_eq!(layout(100, 100), (1, 0, 0));
    }

    #[test]
    fn keys_follow_the_layout() {
        assert_eq!(map_key(&WKey::Named(NamedKey::ArrowUp)), Some(Key::Up));
        assert_eq!(map_key(&WKey::Character("Y".into())), Some(Key::Char('Y')));
        assert_eq!(map_key(&WKey::Named(NamedKey::Shift)), None);
    }
}
