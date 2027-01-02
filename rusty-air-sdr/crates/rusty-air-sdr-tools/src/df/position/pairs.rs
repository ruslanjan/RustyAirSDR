// SPDX-License-Identifier: GPL-3.0-or-later

//! Preserve the seeded RANSAC trials without allocating every pair of bearings.
use crate::util::Rng;
const LIMIT: usize = 400;

pub(super) fn candidates(n: usize) -> Vec<(usize, usize)> {
    // Number of pairs before row i in (0,1), (0,2), ..., (1,2), ...
    // Widen before multiplication, including on 32-bit phones.
    let before = |i: usize| (i as u128) * (2 * n as u128 - i as u128 - 1) / 2;
    if n < 2 {
        return Vec::new();
    }
    let count = before(n - 1);
    if count <= LIMIT as u128 {
        return (0..n)
            .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
            .collect();
    }
    let mut rng = Rng::new(12345);
    (0..LIMIT)
        .map(|_| {
            let rank = ((rng.u01() * count as f64) as u128).min(count - 1);
            let (mut lo, mut hi) = (0, n - 1);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if before(mid) <= rank {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            (lo, lo + 1 + (rank - before(lo)) as usize)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_order_and_same_seeded_draws_as_enumeration() {
        for n in [0, 1, 2, 3, 28, 29, 30, 31, 100, 513] {
            let all: Vec<_> = (0..n)
                .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
                .collect();
            let mut rng = Rng::new(12345);
            let expected = if all.len() <= 400 {
                all
            } else {
                (0..400)
                    .map(|_| all[((rng.u01() * all.len() as f64) as usize).min(all.len() - 1)])
                    .collect()
            };
            assert_eq!(candidates(n), expected);
        }
    }

    #[test]
    fn large_case_stays_bounded() {
        let pairs = candidates(1_000_000);
        assert_eq!(pairs.len(), 400);
        assert!(pairs.iter().all(|&(i, j)| i < j && j < 1_000_000));
    }
}
