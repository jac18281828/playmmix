//! Helpers shared by the unit tests of several modules.

/// Most calls `repeat_until` makes. The fixtures it drives halt within a
/// handful of steps or chunks, so this leaves ample room.
pub(crate) const MAX_ATTEMPTS: usize = 1_000;

/// Call `attempt` until it returns `Some`, and return that value. Panics
/// after `MAX_ATTEMPTS` calls, so a regression that keeps a program from
/// halting, or a run from stopping, fails its test at once instead of
/// spinning a core and growing memory without end.
pub(crate) fn repeat_until<T>(mut attempt: impl FnMut() -> Option<T>) -> T {
    for _ in 0..MAX_ATTEMPTS {
        if let Some(done) = attempt() {
            return done;
        }
    }
    panic!(
        "no result after {MAX_ATTEMPTS} attempts: the program never halted or the run never stopped"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_the_first_result_and_stops_calling() {
        let mut calls = 0;
        let done = repeat_until(|| {
            calls += 1;
            (calls == 3).then_some("third")
        });
        assert_eq!(done, "third");
        assert_eq!(calls, 3);
    }

    #[test]
    #[should_panic(expected = "never halted")]
    fn gives_up_after_the_attempt_limit() {
        repeat_until(|| None::<()>);
    }
}
