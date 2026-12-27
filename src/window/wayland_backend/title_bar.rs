//! The title bar, borders, and shadow of a window whose compositor leaves
//! them to the app, as GNOME's does.

use std::fmt::{self, Debug, Formatter};
use std::mem;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use sctk_adwaita::{AdwaitaFrame, FrameConfig};
use smithay_client_toolkit::compositor::CompositorState;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::client::{Proxy as _, QueueHandle};
use smithay_client_toolkit::reexports::csd_frame::{
    DecorationsFrame as _, FrameAction, FrameClick, WindowManagerCapabilities, WindowState,
};
use smithay_client_toolkit::shell::xdg::window::{DecorationMode, Window, WindowConfigure};
use smithay_client_toolkit::shm::Shm;
use smithay_client_toolkit::subcompositor::SubcompositorState;

use super::super::{ColorScheme, CursorIcon, LogicalPosition, LogicalSize};
use super::popup::LogicalRect;
use super::state::State;

// ========================================================================
// Data Structures
// ========================================================================

/// The title bar of one window, there only while misty draws it.
pub(super) struct TitleBar {
    /// What the compositor can do, which says what buttons there are.
    capabilities: WindowManagerCapabilities,
    /// What is drawn, while the compositor leaves it to the app.
    frame: Option<AdwaitaFrame<State>>,
    /// Whether the bar was pressed to move the window, which starts once the
    /// pointer moves, so a double click is not a move.
    held: bool,
    /// Whether it is dark or light, as the user asked of apps.
    scheme: ColorScheme,
    /// How the window was last shown.
    shown: WindowState,
    title: String,
    /// Whether the app wants one; a frameless window has none anywhere.
    wanted: bool,
}

/// What a title bar is made with.
pub(super) struct Drawing<'a> {
    pub(super) compositor: &'a Arc<CompositorState>,
    pub(super) queue: &'a QueueHandle<State>,
    pub(super) shm: &'a Shm,
    pub(super) subcompositor: Option<&'a Arc<SubcompositorState>>,
}

// ========================================================================
// TitleBar Implementations
// ========================================================================

impl TitleBar {
    /// The bar of a window named `title`, which has one if `wanted`.
    pub(super) fn new(title: &str, wanted: bool) -> Self {
        Self {
            capabilities: WindowManagerCapabilities::empty(),
            frame: None,
            held: false,
            scheme: ColorScheme::Light,
            shown: WindowState::empty(),
            title: title.to_owned(),
            wanted,
        }
    }

    // --------------------------------------------------------------------
    // How it looks
    // --------------------------------------------------------------------

    /// Comes, goes, and changes as `configure` says of `window`, shown at
    /// `scale_factor`. Says whether the window must be laid out anew.
    pub(super) fn follow(
        &mut self,
        window: &Window,
        configure: &WindowConfigure,
        scale_factor: f64,
        drawing: &Drawing<'_>,
    ) -> bool {
        let had_frame = self.frame.is_some();
        let is_ours = self.wanted && configure.decoration_mode == DecorationMode::Client;
        match drawing.subcompositor {
            Some(subcompositor) if is_ours && !had_frame => {
                let made = AdwaitaFrame::new(
                    window,
                    drawing.shm,
                    Arc::clone(drawing.compositor),
                    Arc::clone(subcompositor),
                    drawing.queue.clone(),
                    colors_of(self.scheme),
                );
                match made {
                    Ok(mut frame) => {
                        frame.set_title(self.title.as_str());
                        frame.set_scaling_factor(scale_factor);
                        self.frame = Some(frame);
                    }
                    Err(error) => {
                        log::warn!("the window has no title bar: {error}");
                        self.wanted = false;
                    }
                }
            }
            _ if !is_ours => self.frame = None,
            _ => {}
        }
        let shown = configure.state;
        let changed = self.shown.symmetric_difference(shown);
        self.shown = shown;
        let came_or_went = had_frame != self.frame.is_some();
        let new_buttons = came_or_went || self.capabilities != configure.capabilities;
        self.capabilities = configure.capabilities;
        if let Some(frame) = &mut self.frame {
            frame.update_state(shown);
            // Forgets where the buttons go, until the bar is laid out anew.
            if new_buttons {
                frame.update_wm_capabilities(configure.capabilities);
            }
        }
        let looks = WindowState::ACTIVATED | WindowState::SUSPENDED;
        new_buttons || !looks.contains(changed)
    }

    /// Fits it around a window of `size`.
    pub(super) fn resize(&mut self, size: LogicalSize<u32>) {
        if let Some(frame) = &mut self.frame {
            let at_least_one = |length| NonZeroU32::new(length).unwrap_or(NonZeroU32::MIN);
            frame.resize(at_least_one(size.width), at_least_one(size.height));
        }
    }

    /// Draws it at `scale_factor` from now on.
    pub(super) fn set_scale(&mut self, scale_factor: f64) {
        if let Some(frame) = &mut self.frame {
            frame.set_scaling_factor(scale_factor);
        }
    }

    /// Draws it for `scheme` from now on.
    pub(super) fn set_scheme(&mut self, scheme: ColorScheme) {
        if self.scheme == scheme {
            return;
        }
        self.scheme = scheme;
        if let Some(frame) = &mut self.frame {
            frame.set_config(colors_of(scheme));
        }
    }

    /// Has it say `title`.
    pub(super) fn set_title(&mut self, title: &str) {
        title.clone_into(&mut self.title);
        if let Some(frame) = &mut self.frame {
            frame.set_title(title);
        }
    }

    /// Whether it changed since it was drawn.
    pub(super) fn is_dirty(&self) -> bool {
        self.frame.as_ref().is_some_and(|frame| frame.is_dirty())
    }

    /// Draws it where it changed, and says whether that shows only with the
    /// window's next frame.
    pub(super) fn draw(&mut self) -> bool {
        self.is_dirty() && self.frame.as_mut().is_some_and(|frame| frame.draw())
    }

    // --------------------------------------------------------------------
    // The room it takes
    // --------------------------------------------------------------------

    /// How high it is; nothing while there is none.
    fn height(&self) -> u32 {
        self.frame
            .as_ref()
            .map_or(0, |frame| frame.add_borders(0, 0).1)
    }

    /// The height left for the window's content of `height` with the bar.
    pub(super) fn below(&self, height: u32) -> u32 {
        height.saturating_sub(self.height()).max(1)
    }

    /// The window of content `size` and its bar, in the content's
    /// coordinates: what the compositor takes for the window.
    pub(super) fn around(&self, size: LogicalSize<u32>) -> LogicalRect {
        let height = self.height() as i32;
        let LogicalSize {
            width,
            height: below,
        } = size.cast::<i32>();
        LogicalRect {
            position: LogicalPosition::new(0, -height),
            size: LogicalSize::new(width, below + height),
        }
    }

    // --------------------------------------------------------------------
    // The pointer over it
    // --------------------------------------------------------------------

    /// Follows the pointer to `position` on `surface`, a part of it, and
    /// gives the shape the pointer has there.
    pub(super) fn point(
        &mut self,
        surface: &WlSurface,
        (x, y): (f64, f64),
        time: Duration,
    ) -> Option<CursorIcon> {
        self.frame
            .as_mut()?
            .click_point_moved(time, &surface.id(), x, y)
    }

    /// Whether the window is to be moved now that the pointer has.
    pub(super) fn take_move(&mut self) -> bool {
        mem::take(&mut self.held)
    }

    /// The pointer went elsewhere.
    pub(super) fn leave(&mut self) {
        self.held = false;
        if let Some(frame) = &mut self.frame {
            frame.click_point_left();
        }
    }

    /// Takes `click`, `pressed` or let go, and gives what it asks for.
    pub(super) fn click(
        &mut self,
        click: FrameClick,
        pressed: bool,
        time: Duration,
    ) -> Option<FrameAction> {
        self.held = false;
        match self.frame.as_mut()?.on_click(time, click, pressed)? {
            FrameAction::Move => {
                self.held = true;
                None
            }
            action => Some(action),
        }
    }
}

impl Debug for TitleBar {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("TitleBar")
            .field("title", &self.title)
            .field("wanted", &self.wanted)
            .finish_non_exhaustive()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The colors of a title bar in `scheme`.
fn colors_of(scheme: ColorScheme) -> FrameConfig {
    match scheme {
        ColorScheme::Dark => FrameConfig::dark(),
        ColorScheme::Light => FrameConfig::light(),
    }
}
