//! gofountain's Luby transform helpers, ported so the block composition matches the Go
//! sender exactly: same distribution, same PRNG draws, same order.

use super::rand::GoRand;

/// The ideal soliton CDF txqr uses (not a robust soliton), cumulative; `cdf[n] == 1.
/// Index 0 is never picked.
pub(crate) fn soliton_distribution(n: usize) -> Vec<f64> {
    let mut cdf = vec![0.0; n + 1];
    if n == 0 {
        return cdf;
    }

    cdf[1] = 1.0 / n as f64;
    for i in 2..cdf.len() {
        cdf[i] = cdf[i - 1] + 1.0 / (i as f64 * (i - 1) as f64);
    }
    cdf
}

/// Source block indices XORed into the block with the given code.
pub(crate) fn pick_indices(
    rng: &mut GoRand,
    source_blocks: usize,
    cdf: &[f64],
    block_code: i64,
) -> Vec<usize> {
    // gofountain reseeds per block code, so composition depends on the code alone.
    rng.seed(block_code);
    let degree = pick_degree(rng, cdf);
    sample_uniform(rng, degree, source_blocks)
}

/// Go's `partition` from RFC 5053 §5.3.1.2: split `i` into `j` near-equal pieces.
pub(crate) struct Partition {
    pub(crate) len_long: usize,
    pub(crate) len_short: usize,
    pub(crate) num_long: usize,
}

pub(crate) fn partition(i: usize, j: usize) -> Partition {
    let len_long = i.div_ceil(j);
    let len_short = i / j;
    let num_long = i - (len_short * j);
    let num_short = j - num_long;
    Partition {
        len_long: if num_long == 0 { 0 } else { len_long },
        len_short: if num_short == 0 { 0 } else { len_short },
        num_long,
    }
}

/// XOR with Go's block semantics: padding counts as zero, result is the longer input.
pub(crate) fn xor(left: &[u8], right: &[u8]) -> Vec<u8> {
    let mut result = if left.len() >= right.len() {
        left.to_vec()
    } else {
        right.to_vec()
    };

    let shorter = left.len().min(right.len());
    for i in 0..shorter {
        result[i] = left[i] ^ right[i];
    }

    // The tail belongs to whichever side is longer, and was already copied.
    result
}

fn pick_degree(rng: &mut GoRand, cdf: &[f64]) -> usize {
    let r = rng.float64();
    let d = search_float64s(cdf, r);
    if cdf[d] > r {
        d
    } else if d < cdf.len() - 1 {
        d + 1
    } else {
        cdf.len() - 1
    }
}

/// Go's `sort.SearchFloat64s`: first index with `cdf[index] >= value`.
fn search_float64s(cdf: &[f64], value: f64) -> usize {
    let mut lo = 0;
    let mut hi = cdf.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if cdf[mid] >= value {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

fn sample_uniform(rng: &mut GoRand, count: usize, max: usize) -> Vec<usize> {
    if count >= max {
        return (0..max).collect();
    }

    let mut picks = Vec::with_capacity(count);
    let mut seen = vec![false; max];
    while picks.len() < count {
        let pick = rng.int31n(max as i32) as usize;
        if !seen[pick] {
            seen[pick] = true;
            picks.push(pick);
        }
    }

    picks.sort_unstable();
    picks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partitions_like_go() {
        let p = partition(16, 1);
        assert_eq!((p.len_long, p.len_short, p.num_long), (0, 16, 0));

        let p = partition(1366, 14);
        assert_eq!((p.len_long, p.len_short, p.num_long), (98, 97, 8));
    }

    #[test]
    fn xor_is_the_longer_input_xored() {
        assert_eq!(xor(&[], &[1, 2]), vec![1, 2]);
        assert_eq!(xor(&[0xFF, 0x0F], &[0x0F]), vec![0xF0, 0x0F]);
        assert_eq!(xor(&[1, 2, 3], &[4, 5]), vec![5, 7, 3]);
    }

    #[test]
    fn soliton_cdf_is_cumulative_and_normalized() {
        for n in 2..200usize {
            let cdf = soliton_distribution(n);
            assert!((cdf[n] - 1.0).abs() < 1e-12);
            assert!(cdf.windows(2).skip(1).all(|pair| pair[1] >= pair[0]));
        }
    }
}
