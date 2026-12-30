//! The widgets an app that drives its own window composes in it, each
//! keeping the [`Widget`](crate::Widget) contract, with what they share:
//! list keys, glides, drags, popups, and the command registry, and the
//! bars around a window's content: the [`TitleBar`], the [`TabStrip`], the
//! [`StatusBar`], and the [`SplitView`] of panes.
//! An app described as a tree of elements builds the same widgets with
//! the functions of [`view`](crate::view) instead.

pub(crate) mod action_menu;
pub(crate) mod age_label;
pub(crate) mod band;
pub(crate) mod breadcrumb;
pub(crate) mod button;
pub(crate) mod checkbox;
pub(crate) mod close_button;
pub(crate) mod code_view;
pub(crate) mod color_field;
pub(crate) mod command;
pub(crate) mod completion_list;
pub(crate) mod date_picker;
pub(crate) mod detail_card;
pub(crate) mod dialog;
pub(crate) mod document;
pub(crate) mod draft;
pub(crate) mod drag;
pub(crate) mod drop_list;
pub(crate) mod find;
pub(crate) mod find_card;
pub(crate) mod flow_list;
pub(crate) mod glide;
pub(crate) mod grid_scroll;
pub(crate) mod hex_view;
#[cfg(feature = "highlight")]
pub(crate) mod highlight;
pub(crate) mod hints;
pub(crate) mod icon_grid;
pub(crate) mod image_view;
pub(crate) mod info_card;
pub(crate) mod key_capture;
pub(crate) mod key_hint;
pub(crate) mod label;
pub(crate) mod list_dialog;
pub(crate) mod list_keys;
pub(crate) mod list_view;
pub(crate) mod loading;
pub(crate) mod menu;
pub(crate) mod names_field;
pub(crate) mod number_range;
pub(crate) mod paged_popup;
pub mod picker;
pub(crate) mod popup;
pub(crate) mod popup_frame;
pub(crate) mod progress;
pub(crate) mod radio;
pub(crate) mod rich_text;
pub(crate) mod row_content;
pub(crate) mod scroll_view;
pub(crate) mod scrollbar;
pub(crate) mod select;
pub(crate) mod slider;
pub(crate) mod split_view;
pub(crate) mod status_bar;
pub(crate) mod stepper;
pub(crate) mod tab_strip;
pub(crate) mod table;
pub(crate) mod text_area;
mod text_drag;
pub(crate) mod text_field;
mod text_runs;
pub(crate) mod thumbnails;
pub(crate) mod tile_grid;
pub(crate) mod tiles;
pub(crate) mod title_bar;
pub(crate) mod toast;
pub(crate) mod toolbar;
pub(crate) mod tooltip;
pub(crate) mod trace;
pub(crate) mod tree_view;
pub(crate) mod viewport;

// ========================================================================
// Constants
// ========================================================================

/// The thickness of the accent ring around a focused control (a button,
/// a checkbox, a slider), in logical pixels, so every control shows the
/// focus alike.
pub(crate) const FOCUS_STROKE: f32 = 1.0;

// ========================================================================
// Public API
// ========================================================================

pub use self::split_view::{DropZone, SplitView, SplitViewResponse};
pub use self::status_bar::{
    ModeBadge, StatusBar, StatusBarResponse, StatusLine, StatusPrompt, StatusSegment,
};
pub use self::tab_strip::{
    TabBadge, TabClose, TabDrag, TabId, TabStrip, TabStripHit, TabStripResponse, TabStyle, TabWidth,
};
pub use self::title_bar::{
    TitleAlign, TitleBar, TitleBarButton, TitleBarHit, TitleBarResponse, WindowButton,
    WindowButtons,
};
pub use action_menu::{
    ActionMenu, ActionMenuCommand, ActionMenuResponse, ActionMenuRow, ActionMenuSwitch, SwitchKind,
};
pub use age_label::{AgeLabel, AgeLabelProps};
pub use breadcrumb::{Breadcrumb, BreadcrumbProps, BreadcrumbResponse, Crumb};
pub use button::{Button, ButtonProps, ButtonResponse, ButtonVariant};
pub use checkbox::{Checkbox, CheckboxProps, CheckboxResponse};
pub use code_view::{CodeView, CodeViewResponse, GutterMark, Highlight};
pub use color_field::{ColorField, ColorFieldProps, ColorFieldResponse};
pub use command::{
    Command, CommandError, CommandKeys, CommandRegistry, ConflictKind, InvalidKeys, KeyConflict,
    KeyScope, MenuSlot,
};
pub use completion_list::{CompletionList, CompletionListResponse, CompletionRow};
pub use date_picker::{CalendarDate, DatePicker, DatePickerResponse};
pub use detail_card::DetailCard;
pub use dialog::{Dialog, DialogButton, DialogResponse};
#[cfg(feature = "html")]
pub use document::html::{ClassStyle, HtmlOptions, ImageSource};
pub use document::{
    Block, BlockImage, BlockStyle, Container, CustomBlock, CustomHeight, DataLink, Document,
    Heading, HeightForWidth, HighlightedCode, Inline, Link, ListBlock, ListItem, TableBlock,
    TableRow,
};
pub use drag::{
    Drag, DragResponse, Dropped, FileDrop, FileDropEvent, FileDropped, FileHover, draw_drop_target,
};
pub use drop_list::{DropList, DropListResponse, DropRow};
pub use find::{FindCase, find_matches, highlight_matches};
pub use find_card::{FindCard, FindCardResponse};
pub use flow_list::{
    FlowList, FlowListResponse, FlowSource, RowPointer, RowPointerKind, ScrollAlign,
};
pub use grid_scroll::{GridLayout, GridLine, GridScroll};
pub use hex_view::{ByteSource, HexView, HexViewResponse};
#[cfg(feature = "highlight")]
pub use highlight::Highlighter;
pub use hints::{Hints, HintsError, HintsResponse};
pub use icon_grid::{GridData, GridSource, IconGrid, IconGridResponse};
pub use image_view::ImageView;
pub use info_card::InfoCard;
pub use key_capture::{KeyCapture, KeyCaptureProps, KeyCaptureResponse, KeyEdit};
pub use key_hint::{KeyHint, KeyHintEntry, KeyHintResponse};
pub use label::{
    draw_keycap, draw_label, draw_styled_label, fit_label, label_space, label_width,
    styled_label_width,
};
pub use list_dialog::{ListDialog, ListDialogResponse};
pub use list_keys::{FilterLayout, FilterNav, ListKeys, filter_nav};
pub use list_view::{List, ListResponse, ListSource, RowDrop};
pub use loading::LoadingIndicator;
pub use menu::{Menu, MenuEntry, MenuItem, MenuResponse};
pub use names_field::{NamesField, NamesFieldProps, NamesFieldResponse};
pub use number_range::NumberRange;
pub use paged_popup::{PagedEntry, PagedPopup, PagedPopupResponse};
pub use picker::{Picker, PickerPlacement, PickerTick, QueryStyle, command_palette};
pub use popup::{Popup, PopupSide, draw_backdrop, fill_popup_header};
pub use popup_frame::{
    FrameHeader, FrameParts, PopupFrame, PopupPlacement, draw_frame_header, frame_header_height,
    frame_title,
};
pub use progress::{ProgressBar, ProgressProps};
pub use radio::{RadioGroup, RadioGroupProps, RadioGroupResponse};
pub use rich_text::{
    ContextPress, Mark, MarkStyle, PageSize, Paged, PlacedBlock, RichText, RichTextPos,
    RichTextResponse, ScrollAmount,
};
pub use row_content::{Badge, RowContent};
pub use scroll_view::{ScrollView, ScrollViewResponse};
pub use scrollbar::{ScrollMetrics, Scrollbar, ScrollbarResponse};
pub use select::{Select, SelectProps, SelectResponse};
pub use slider::{NumberProps, Slider, SliderResponse};
pub use stepper::{Stepper, StepperResponse};
pub use table::{
    CellBorder, CellBorders, CellRange, CellTrend, HeaderMenu, HeaderStyle, SortDirection, SortKey,
    Table, TableCellStyle, TableCells, TableColumn, TableResponse, TableSource,
};
pub use text_area::{TextArea, TextAreaProps, TextAreaResponse};
pub use text_field::{TextField, TextFieldProps, TextFieldResponse};
pub use thumbnails::{Thumbnail, Thumbnails};
pub use tile_grid::{Tile, TileBadge, TileGrid, TileGridResponse, TileSource};
pub use tiles::{TileKey, TileSet};
pub use toast::{Corner, SeverityMark, Toasts, ToastsResponse};
pub use toolbar::{ToolButton, Toolbar, ToolbarItem, ToolbarResponse};
pub use tooltip::{Tooltip, TooltipPlacement};
pub use tree_view::{TreeDrop, TreeItem, TreeItems, TreeView, TreeViewResponse};
pub use viewport::{Viewport, ViewportResponse};
