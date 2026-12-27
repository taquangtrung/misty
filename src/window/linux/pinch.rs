//! A touchpad's pinch, whose fingers are told as how far apart they are now
//! against where the pinch began.

// ========================================================================
// Data Structures
// ========================================================================

/// A pinch going on over the window `W` names.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pinch<W> {
    /// How far apart the fingers last were, 1 for as they began.
    scale: f64,
    pub(crate) window: W,
}

// ========================================================================
// Pinch Implementations
// ========================================================================

impl<W> Pinch<W> {
    /// One that begins over `window`.
    pub(crate) fn over(window: W) -> Self {
        Self { scale: 1.0, window }
    }

    /// Takes the fingers to `scale` and gives by what part of its size that
    /// grows what they hold; nothing for a scale that is none.
    pub(crate) fn step_to(&mut self, scale: f64) -> Option<f64> {
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let grown = scale / self.scale - 1.0;
        self.scale = scale;
        Some(grown)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_each_step_of_a_pinch_grows_from_the_one_before() {
        let mut pinch = Pinch::over(());
        assert_eq!(pinch.step_to(2.0), Some(1.0));
        assert_eq!(pinch.step_to(3.0), Some(0.5), "not twice again");
        assert_eq!(pinch.step_to(0.0), None);
        assert_eq!(pinch.step_to(1.5), Some(-0.5), "back together");
    }
}
