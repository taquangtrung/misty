//! A plot of a made-up price over a year of days: candles with a moving
//! average over them, the volume traded under them in columns colored by
//! whether the day rose, and each day's change below that. Move the
//! pointer over it for the crosshair and each pane's values; drag to pan
//! and turn the wheel to zoom. Tab gives it the keyboard: `h` and `l` (or
//! the arrows) move the crosshair, `+` and `-` zoom, `0` goes back to the
//! newest days, and Esc drops the crosshair. `t` switches between the
//! dark and the light theme; Ctrl+Q quits.
//!
//! ```sh
//! cargo run -p misty --example plot --features plot
//! ```

use misty::view::{Ohlc, Pane, PlotView, Series, plot};
use misty::{
    App, AppCx, Element, Key, KeyCode, Mods, Size, Theme, ThemeToken, WindowId, WindowOptions,
};

// ========================================================================
// Constants
// ========================================================================

/// The window title.
const TITLE: &str = "misty plot";

/// The window's size, in logical pixels.
const SIZE: Size = Size::new(1100, 700);

/// How many days the price runs over.
const DAYS: usize = 365;

/// How many days the plot shows at first.
const SHOWN: usize = 120;

/// The days the moving average spans.
const AVERAGE_DAYS: usize = 20;

/// The price on the first day.
const START_PRICE: f64 = 100.0;

/// The seed of the made-up price's walk, so every run draws the same.
const SEED: u64 = 0x5eed_cafe;

/// The largest day's move, as a share of the price.
const MOST_MOVE: f64 = 0.04;

/// The shares traded on a quiet day.
const BASE_VOLUME: f64 = 1_000_000.0;

/// The days of a month, for labeling days as dates.
const MONTH_DAYS: usize = 30;

/// The months' short names.
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

// ========================================================================
// Data Structures
// ========================================================================

/// The demo: a year of a made-up price and the plot's view of it.
struct Prices {
    /// The moving average of the closes.
    average: Vec<Option<f64>>,
    /// Each day's change from the day before.
    changes: Vec<Option<f64>>,
    /// Each day's prices.
    periods: Vec<Ohlc>,
    /// Whether each day closed at or above its open.
    rising: Vec<bool>,
    /// The colors the window is drawn in.
    theme: Theme,
    /// What part of the year is shown, and where the crosshair is.
    view: PlotView,
    /// The shares traded each day.
    volume: Vec<Option<f64>>,
}

// ========================================================================
// Prices Implementations
// ========================================================================

impl Prices {
    /// A year of a made-up price, its newest days shown.
    fn new() -> Self {
        let mut random = SEED;
        let mut close = START_PRICE;
        let mut periods = Vec::with_capacity(DAYS);
        let mut volume = Vec::with_capacity(DAYS);
        for _ in 0..DAYS {
            let open = close;
            close = open * (1.0 + MOST_MOVE * (next_unit(&mut random) * 2.0 - 1.0));
            let high = open.max(close) * (1.0 + MOST_MOVE / 2.0 * next_unit(&mut random));
            let low = open.min(close) * (1.0 - MOST_MOVE / 2.0 * next_unit(&mut random));
            periods.push(Ohlc::new(open, high, low, close));
            volume.push(Some(BASE_VOLUME * (1.0 + 2.0 * next_unit(&mut random))));
        }
        let closes: Vec<f64> = periods.iter().map(|period| period.close).collect();
        Self {
            average: moving_average(&closes, AVERAGE_DAYS),
            changes: periods
                .iter()
                .map(|period| Some(period.close - period.open))
                .collect(),
            rising: periods.iter().map(Ohlc::is_rising).collect(),
            periods,
            theme: Theme::dark(),
            view: PlotView::new(SHOWN),
            volume,
        }
    }
}

impl App for Prices {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        plot(self.view, self.periods.len())
            .pane(
                Pane::new(3.0)
                    .unit("USD")
                    .series(Series::candles(&self.periods).named("Price"))
                    .series(
                        Series::line(&self.average)
                            .named("Average")
                            .tone(ThemeToken::Accent),
                    ),
            )
            .pane(
                Pane::new(1.0)
                    .series(Series::rising_columns(&self.volume, &self.rising).named("Volume"))
                    .format(|shares| format!("{:.1}M", shares / BASE_VOLUME)),
            )
            .pane(
                Pane::new(1.0)
                    .series(Series::signed_columns(&self.changes).named("Change"))
                    .guide(0.0),
            )
            .labels(day_label)
            .on_change(|app: &mut Self, view| app.view = view)
            .name("Price")
            .into()
    }

    /// Switches the theme on `t`; quits on Ctrl+Q.
    fn key(&mut self, key: Key, cx: &mut AppCx<'_>) -> bool {
        match (key.code, key.mods) {
            (KeyCode::Char('t'), Mods::NONE) => {
                self.theme = match self.theme.background == Theme::dark().background {
                    true => Theme::light(),
                    false => Theme::dark(),
                };
            }
            (KeyCode::Char('q'), Mods::CTRL) => cx.exit(),
            _ => return false,
        }
        true
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The next number from `state`, between 0 and 1: a small generator, so
/// the demo needs no crate for randomness.
fn next_unit(state: &mut u64) -> f64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as f64 / (1u64 << 53) as f64
}

/// The average of the last `days` of `values`, from the day it first has
/// that many.
fn moving_average(values: &[f64], days: usize) -> Vec<Option<f64>> {
    (0..values.len())
        .map(|day| {
            let start = (day + 1).checked_sub(days)?;
            Some(values[start..=day].iter().sum::<f64>() / days as f64)
        })
        .collect()
}

/// Day `day` of the year as a month and a day, months taken as 30 days.
fn day_label(day: usize) -> String {
    let month = MONTHS[(day / MONTH_DAYS) % MONTHS.len()];
    format!("{month} {}", day % MONTH_DAYS + 1)
}

fn main() -> Result<(), misty::Error> {
    misty::run_app(Prices::new(), WindowOptions::new(TITLE).with_size(SIZE))
}
