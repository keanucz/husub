//! Cutting a video into pieces, and choosing which piece to make next.

use std::collections::BTreeSet;

/// How far a cut may move from its planned place to reach a quiet moment, in seconds.
const REACH: f64 = 3.0;
/// Loudness is compared in steps of this many seconds.
const STEP: f64 = 0.1;
/// About how long it takes to make a piece, in seconds. The viewer watches on in the meantime.
const MAKING: f64 = 8.0;

/// Evenly spaced cuts from the start to the end. A short tail is made part of the last piece.
pub fn plan(duration: f64, piece: f64) -> Vec<f64> {
    let mut cuts = vec![0.0];
    let mut last = 0.0;
    while duration - last > piece * 1.5 {
        last += piece;
        cuts.push(last);
    }
    cuts.push(duration.max(0.0));
    cuts
}

/// Evenly spaced cuts from the start to the end, so that no part is longer than `longest`.
pub fn evenly(duration: f64, longest: f64) -> Vec<f64> {
    let count = (duration / longest).ceil().max(1.0);
    (0..=count as usize).map(|number| duration * number as f64 / count).collect()
}

/// Moves each inner cut to the quietest moment nearby, so that no word is cut in half.
pub fn move_to_quiet(samples: &[i16], rate: usize, planned: &[f64]) -> Vec<f64> {
    let step = ((STEP * rate as f64) as usize).max(1);
    let mut cuts = planned.to_vec();
    for index in 1..planned.len().saturating_sub(1) {
        let from = ((planned[index] - REACH) * rate as f64).max(cuts[index - 1] * rate as f64) as usize + step;
        let to = (((planned[index] + REACH) * rate as f64) as usize).min(samples.len().saturating_sub(step));
        let window = samples.get(from..to).unwrap_or_default();
        let middle_of = |number: usize| (from + number * step + step / 2) as f64 / rate as f64;
        // Equally quiet moments (steady music, silence) keep the cut as close to its planned place as possible.
        let quietest = window
            .chunks_exact(step)
            .enumerate()
            .map(|(number, moment)| (loudness(moment), (middle_of(number) - planned[index]).abs(), middle_of(number)))
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        if let Some((_, _, moment)) = quietest {
            cuts[index] = moment;
        }
    }
    cuts
}

fn loudness(samples: &[i16]) -> u64 {
    samples.iter().map(|&sample| u64::from(sample.unsigned_abs()).pow(2)).sum()
}

/// The piece the viewer will be in once it is made, then the one being watched, then onward from there, then whatever is
/// left before it.
pub fn next(pending: &BTreeSet<usize>, cuts: &[f64], position: f64) -> Option<usize> {
    let last = cuts.len().saturating_sub(2);
    let piece_at = |moment: f64| (0..last).find(|&index| moment < cuts[index + 1]).unwrap_or(last);
    let soon = pending.get(&piece_at(position + MAKING));
    soon.or_else(|| pending.range(piece_at(position)..).next()).or_else(|| pending.first()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 1000;

    #[test]
    fn cuts_cover_the_video_and_fold_in_a_short_tail() {
        assert_eq!(plan(200.0, 60.0), [0.0, 60.0, 120.0, 200.0]);
        assert_eq!(plan(45.0, 60.0), [0.0, 45.0]);
        assert_eq!(plan(0.0, 60.0), [0.0, 0.0]);
    }

    #[test]
    fn even_cuts_leave_no_part_too_long() {
        assert_eq!(evenly(60.0, 24.0), [0.0, 20.0, 40.0, 60.0]);
        assert_eq!(evenly(24.0, 24.0), [0.0, 24.0]);
        assert_eq!(evenly(0.0, 24.0), [0.0, 0.0]);
    }

    #[test]
    fn a_cut_moves_to_the_quietest_moment_nearby() {
        let mut samples = vec![1000; 120 * RATE];
        samples[61_500..61_700].fill(0);
        let cuts = move_to_quiet(&samples, RATE, &[0.0, 60.0, 120.0]);
        assert_eq!((cuts[0], cuts[2]), (0.0, 120.0));
        assert!((61.5..=61.7).contains(&cuts[1]), "{}", cuts[1]);
    }

    #[test]
    fn a_cut_stays_close_to_its_place_when_everything_is_equally_loud() {
        let cuts = move_to_quiet(&vec![1000; 120 * RATE], RATE, &[0.0, 60.0, 120.0]);
        assert!((cuts[1] - 60.0).abs() <= 0.1, "{}", cuts[1]);
    }

    #[test]
    fn a_cut_outside_the_sound_is_left_alone() {
        let samples = vec![1000; 10 * RATE];
        assert_eq!(move_to_quiet(&samples, RATE, &[0.0, 10.0]), [0.0, 10.0]);
        assert_eq!(move_to_quiet(&samples, RATE, &[0.0, 60.0, 120.0]), [0.0, 60.0, 120.0]);
        assert_eq!(move_to_quiet(&[], RATE, &[0.0, 60.0, 120.0]), [0.0, 60.0, 120.0]);
    }

    fn next_of(pending: &[usize], position: f64) -> Option<usize> {
        next(&pending.iter().copied().collect(), &[0.0, 60.0, 120.0, 200.0], position)
    }

    #[test]
    fn a_piece_that_is_nearly_over_comes_after_the_one_that_follows_it() {
        assert_eq!(next_of(&[0, 1, 2], 45.0), Some(0));
        assert_eq!(next_of(&[0, 1, 2], 55.0), Some(1));
        assert_eq!(next_of(&[0, 2], 55.0), Some(0), "but before the rest, as the viewer may have paused");
    }

    #[test]
    fn the_piece_being_watched_comes_first_then_onward_then_what_was_skipped() {
        assert_eq!(next_of(&[0, 1, 2], 70.0), Some(1));
        assert_eq!(next_of(&[0, 1, 2], 60.0), Some(1), "a cut belongs to the piece after it");
        assert_eq!(next_of(&[0, 2], 70.0), Some(2));
        assert_eq!(next_of(&[0], 130.0), Some(0));
        assert_eq!(next_of(&[0, 1, 2], 5000.0), Some(2), "past the end counts as the last piece");
        assert_eq!(next_of(&[], 0.0), None);
    }
}
