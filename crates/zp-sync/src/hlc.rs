//! The hybrid logical clock that stamps item versions (`docs/spec/sync.md` §3).
//!
//! ```text
//! stamp = unix_ms(48 bits) << 16 | counter(16 bits)
//! ```
//!
//! Stamps order versions across devices. They follow the wall clock when it
//! behaves, and keep increasing when it stalls, jumps back, or lags behind
//! stamps received from other devices.
//!
//! A stamp far ahead of the local clock, from a device whose clock was wrong,
//! is taken in like any other, but the clock does not follow it: it orders the
//! versions of its own item and nothing else. Otherwise one wrong clock would
//! drag every device forward for good, or its versions could never be synced.

/// Number of low bits of a stamp used for the logical counter.
pub const COUNTER_BITS: u32 = 16;
/// Largest valid stamp: stamps must fit a signed 64-bit integer.
pub const MAX_STAMP: u64 = i64::MAX as u64;
/// How far ahead of the local time a stamp may lie and still move the clock:
/// 24 hours.
pub const MAX_CLOCK_SKEW_MS: u64 = 24 * 60 * 60 * 1000;
/// Stamps at or beyond this time (the year 4199) are refused. It lies far below
/// [`MAX_STAMP`], so that no version can take the last stamp there is and keep
/// its item from ever being changed again.
pub const MAX_PHYSICAL_MS: u64 = 1 << 46;

/// The wall-clock part of a stamp, in milliseconds since the Unix epoch.
pub const fn physical_ms(stamp: u64) -> u64 {
    stamp >> COUNTER_BITS
}

/// Whether a version with this stamp may be stored at all.
pub const fn is_acceptable(stamp: u64) -> bool {
    physical_ms(stamp) < MAX_PHYSICAL_MS
}

/// Whether the clock may follow this stamp at local time `now_ms`: it lies no
/// further than [`MAX_CLOCK_SKEW_MS`] ahead.
const fn is_plausible(stamp: u64, now_ms: u64) -> bool {
    physical_ms(stamp) <= now_ms.saturating_add(MAX_CLOCK_SKEW_MS)
}

/// A hybrid logical clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hlc {
    last: u64,
}

impl Hlc {
    /// Resumes after the newest stamp already known (0 for a fresh clock).
    pub const fn resume_after(last: u64) -> Self {
        Self { last }
    }

    /// The newest stamp issued or observed so far.
    pub const fn last(&self) -> u64 {
        self.last
    }

    /// Issues the stamp of a new version of an item whose current version has
    /// the stamp `current` (0 for a new item): greater than that one, and than
    /// every stamp the clock has followed.
    ///
    /// A clock left far ahead (this device's own clock was wrong and has been
    /// set right) goes back to the wall clock here.
    ///
    /// `None` if the wall clock or the item is beyond [`MAX_PHYSICAL_MS`].
    pub fn tick(&mut self, now_ms: u64, current: u64) -> Option<u64> {
        if now_ms >= MAX_PHYSICAL_MS {
            return None;
        }
        if !is_plausible(self.last, now_ms) {
            self.last = 0;
        }
        let next = (now_ms << COUNTER_BITS)
            .max(self.last + 1)
            .max(current.checked_add(1)?);
        if !is_acceptable(next) {
            return None;
        }
        self.observe(next, now_ms);
        Some(next)
    }

    /// Records a stamp received from another device at local time `now_ms`, so
    /// that later local stamps order after it, unless it lies too far ahead.
    pub fn observe(&mut self, stamp: u64, now_ms: u64) {
        if is_plausible(stamp, now_ms) {
            self.last = self.last.max(stamp);
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn stamps_follow_the_wall_clock() {
        let mut hlc = Hlc::resume_after(0);
        assert_eq!(hlc.tick(1_000, 0), Some(1_000 << 16));
        assert_eq!(hlc.tick(1_001, 0), Some(1_001 << 16));
        assert_eq!(physical_ms(hlc.last()), 1_001);
    }

    #[test]
    fn same_millisecond_increments_the_counter() {
        let mut hlc = Hlc::resume_after(0);
        assert_eq!(hlc.tick(5, 0), Some(5 << 16));
        assert_eq!(hlc.tick(5, 0), Some((5 << 16) + 1));
        assert_eq!(hlc.tick(5, 0), Some((5 << 16) + 2));
    }

    #[test]
    fn stamps_never_go_backwards() {
        let mut hlc = Hlc::resume_after(0);
        let first = hlc.tick(10_000, 0).unwrap();
        assert_eq!(hlc.tick(3, 0), Some(first + 1));
        // Once the wall clock catches up it takes over again.
        assert_eq!(hlc.tick(10_001, 0), Some(10_001 << 16));
    }

    #[test]
    fn observed_stamps_push_the_clock_forward_only() {
        let mut hlc = Hlc::resume_after(0);
        hlc.tick(1_000, 0).unwrap();
        let remote = (5_000 << 16) + 9;
        hlc.observe(remote, 1_001);
        assert_eq!(hlc.tick(1_001, 0), Some(remote + 1));
        hlc.observe(7, 1_001);
        assert_eq!(hlc.last(), remote + 1);
    }

    #[test]
    fn a_stamp_far_ahead_moves_its_own_item_and_nothing_else() {
        let mut hlc = Hlc::resume_after(0);
        let near = (NOW + MAX_CLOCK_SKEW_MS) << 16;
        let far = (NOW + MAX_CLOCK_SKEW_MS + 1) << 16;
        hlc.observe(far, NOW);
        assert_eq!(hlc.last(), 0);
        // The next version of that item still comes after it ...
        assert_eq!(hlc.tick(NOW, far), Some(far + 1));
        // ... and those of the others follow the wall clock.
        assert_eq!(hlc.tick(NOW, 0), Some(NOW << 16));
        hlc.observe(near, NOW);
        assert_eq!(hlc.tick(NOW, 0), Some(near + 1));
    }

    #[test]
    fn a_clock_set_right_goes_back_to_the_wall_clock() {
        // The device wrote with its clock a year ahead, and the user fixed it.
        let ahead = (NOW + 365 * MAX_CLOCK_SKEW_MS) << 16;
        let mut hlc = Hlc::resume_after(ahead);
        assert_eq!(hlc.tick(NOW, 0), Some(NOW << 16));
        assert_eq!(hlc.tick(NOW, ahead), Some(ahead + 1));
        assert_eq!(hlc.tick(NOW, 0), Some((NOW << 16) + 1));
    }

    #[test]
    fn exhaustion_is_reported_instead_of_wrapping() {
        let mut hlc = Hlc::resume_after(MAX_STAMP);
        assert_eq!(hlc.tick(u64::MAX, 0), None, "an absurd wall clock");
        assert_eq!(hlc.tick(MAX_PHYSICAL_MS, 0), None);
        assert_eq!(hlc.tick(NOW, (MAX_PHYSICAL_MS << 16) - 1), None);
        assert_eq!(hlc.tick(NOW, u64::MAX), None);
        // It has not been spoilt.
        assert_eq!(hlc.tick(NOW, 0), Some(NOW << 16));
    }

    #[test]
    fn stamps_beyond_every_date_are_not_acceptable() {
        assert!(is_acceptable(0));
        assert!(is_acceptable(NOW << 16));
        assert!(is_acceptable((MAX_PHYSICAL_MS << 16) - 1));
        assert!(!is_acceptable(MAX_PHYSICAL_MS << 16));
        assert!(!is_acceptable(MAX_STAMP));
        assert!(!is_acceptable(u64::MAX));
    }

    #[derive(Debug, Clone)]
    enum Event {
        Tick(u64, u64),
        Observe(u64, u64),
    }

    fn time() -> impl Strategy<Value = u64> {
        prop_oneof![0u64..4_000_000_000_000, NOW..NOW + 2 * MAX_CLOCK_SKEW_MS]
    }

    fn stamp() -> impl Strategy<Value = u64> {
        prop_oneof![0u64..MAX_STAMP / 4, time().prop_map(|ms| ms << 16)]
    }

    fn event() -> impl Strategy<Value = Event> {
        prop_oneof![
            (time(), stamp()).prop_map(|(now, current)| Event::Tick(now, current)),
            (time(), stamp()).prop_map(|(now, stamp)| Event::Observe(now, stamp)),
        ]
    }

    proptest! {
        /// Whatever the wall clock and the other devices do, a new version comes
        /// after the one it replaces, and after everything the clock followed
        /// unless that has turned out to lie far ahead.
        #[test]
        fn a_new_version_comes_after_the_one_it_replaces(events in proptest::collection::vec(event(), 1..200)) {
            let mut hlc = Hlc::resume_after(0);
            for event in events {
                let before = hlc.last();
                match event {
                    Event::Tick(now_ms, current) => {
                        let stamp = hlc.tick(now_ms, current).unwrap();
                        prop_assert!(stamp > current);
                        prop_assert!(stamp > before || !is_plausible(before, now_ms));
                        // A stamp never lags behind the wall clock.
                        prop_assert!(physical_ms(stamp) >= now_ms);
                        prop_assert!(is_plausible(hlc.last(), now_ms));
                    }
                    Event::Observe(now_ms, stamp) => {
                        hlc.observe(stamp, now_ms);
                        prop_assert!(hlc.last() >= before);
                        prop_assert!(hlc.last() == before || is_plausible(hlc.last(), now_ms));
                    }
                }
            }
        }

        /// With a well-behaved wall clock and no remote stamps, stamps track it.
        #[test]
        fn stamps_track_an_increasing_wall_clock(mut times in proptest::collection::vec(1u64..4_000_000_000_000, 1..100)) {
            times.sort_unstable();
            times.dedup();
            let mut hlc = Hlc::resume_after(0);
            for now_ms in times {
                prop_assert_eq!(hlc.tick(now_ms, 0), Some(now_ms << COUNTER_BITS));
            }
        }
    }
}
