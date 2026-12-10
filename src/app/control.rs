//! [`Control`]: what a form control (a button, a checkbox, a slider, a
//! text field) offers besides the [`Widget`] contract, so every control is
//! measured, kept in step with the app's state, and read for its changes
//! the same way.
//!
//! A control is *controlled*: its value comes from the app's state, and
//! the user's edits reach the app as values to store, not as state the
//! control keeps. [`Control::sync`] copies the app's props (the value, the
//! options, whether it is enabled) into the control each frame, keeping
//! the view state only the control knows (the caret, the scroll, an open
//! list, a drag); [`Control::changed`] reads the value a response reports,
//! for the app to store; and [`Control::measure`] says how tall the control
//! is drawn at a width, for the app to lay its rows out, in the
//! [`MeasureCx`] of the frame it is drawn in.

use super::super::base::theme::{ControlSize, LabelFont, Spacing, Theme};
use super::super::render::font::CellMetrics;
use super::super::widgets::label::label_space_in;
use super::frame::Frame;
use super::widget::Widget;

// ========================================================================
// Data Structures
// ========================================================================

/// What a control is measured in: the grid's cells, the line its labels
/// are set on, the display's scale, and the theme's spacing. Taken from the
/// frame and theme it is drawn with ([`MeasureCx::new`]), so a control
/// measures as tall as it draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasureCx {
    /// The grid's cells, which text on the cell grid is measured in.
    pub cell: CellMetrics,
    /// How tall a line of a control's label is, in physical pixels: the
    /// line of the theme's [`LabelFont`], a cell's on the grid and the UI
    /// font's ([`Frame::ui_line_height`]) in the proportional font.
    pub label_line: f32,
    /// One unit of the space around a control's labels, in physical
    /// pixels: a cell's width on the grid, an en of the UI font in the
    /// proportional font ([`label_space`](crate::widgets::label_space)).
    pub label_space: f32,
    /// The display's scale factor, from logical pixels to physical.
    pub scale_factor: f64,
    /// The theme's spacing, in logical pixels.
    pub spacing: Spacing,
}

// ========================================================================
// MeasureCx Implementations
// ========================================================================

impl MeasureCx {
    /// What controls drawn in `frame` with `theme` are measured in.
    pub fn new(frame: &Frame, theme: &Theme) -> Self {
        let cell = frame.cell_metrics();
        let font = frame.label_font(theme);
        let label_line = match font {
            LabelFont::Cells => cell.height,
            LabelFont::Proportional => frame.ui_line_height(),
        };
        Self {
            cell,
            label_line,
            label_space: label_space_in(frame, font),
            scale_factor: frame.scale_factor(),
            spacing: theme.spacing,
        }
    }

    /// What a control is measured in on the grid alone, with `cell`'s
    /// metrics at `scale_factor`: its labels a cell tall, the standard
    /// spacing. For a widget measured outside a frame, as a test does.
    pub fn cells(cell: CellMetrics, scale_factor: f64) -> Self {
        Self {
            cell,
            label_line: cell.height,
            label_space: cell.width,
            scale_factor,
            spacing: Spacing::STANDARD,
        }
    }

    /// `logical` pixels in physical ones, whole.
    pub fn px(&self, logical: u16) -> f32 {
        (f32::from(logical) * self.scale_factor as f32).round()
    }

    /// How tall a control of `size` is: a line of its label and the room
    /// above and below it, in whole physical pixels.
    pub fn control_height(&self, size: ControlSize) -> f32 {
        let room = self.spacing.control(size);
        self.label_line.round() + 2.0 * self.px(room.down)
    }

    /// How tall a bar of controls of `size` is: a control and the bar's
    /// inset above and below it, so what it holds fits by construction. A
    /// toolbar, a page's header, and an app's own bar of controls of one
    /// size are all this tall.
    pub fn bar_height(&self, size: ControlSize) -> f32 {
        let room = self.spacing.control(size);
        self.control_height(size) + 2.0 * self.px(room.bar_inset)
    }
}

// ========================================================================
// Traits
// ========================================================================

/// A form control: a [`Widget`] the app measures, hands its state each
/// frame, and reads the values its responses report.
pub trait Control: Widget {
    /// What the app's state says the control shows: its value, its
    /// options, whether it takes input, borrowed for one
    /// [`Control::sync`].
    type Props<'a>
    where
        Self: 'a;

    /// What a change reports for the app to store: the new value.
    type Value;

    /// Copies `props` into the control, keeping the state only the control
    /// knows (the caret, the scroll, an open list, a drag). Props equal to
    /// the last ones change nothing, so the app may call it every frame,
    /// before handing the control an input or drawing it.
    fn sync(&mut self, props: Self::Props<'_>);

    /// How tall the control is drawn `width` pixels wide in `cx`;
    /// `f32::INFINITY` asks the height at any width. Every control takes the
    /// same context, so an app measures each the same way.
    fn measure(&self, width: f32, cx: &MeasureCx) -> f32;

    /// The value `response` reports as changed, for the app to store; `None`
    /// for a response that changed nothing.
    fn changed(&self, response: Self::Response) -> Option<Self::Value>;
}
