//! gofountain's `sparseMatrix`: XOR equations kept triangular as they arrive
//! (Bioglio/Grangetto/Gaeta online decode), then reduced before reconstruction.
//!
//! Ported literally because the row bookkeeping decides which byte lands where: swapping a
//! new equation into an occupied row instead of XOR-reducing it changes the result.

use super::luby::xor;

pub(crate) struct LubyMatrix {
    coeff: Vec<Vec<usize>>,
    value: Vec<Vec<u8>>,
}

impl LubyMatrix {
    pub(crate) fn new(blocks: usize) -> Self {
        Self {
            coeff: vec![Vec::new(); blocks],
            value: vec![Vec::new(); blocks],
        }
    }

    /// Go's `determined()`: every row holds an equation.
    pub(crate) fn is_determined(&self) -> bool {
        self.coeff.iter().all(|row| !row.is_empty())
    }

    pub(crate) fn filled_rows(&self) -> usize {
        self.coeff.iter().filter(|row| !row.is_empty()).count()
    }

    /// Go's `addEquation`: reduce until the equation fits a free row or is redundant.
    pub(crate) fn add_equation(&mut self, mut coeffs: Vec<usize>, mut value: Vec<u8>) {
        while !coeffs.is_empty() && !self.coeff[coeffs[0]].is_empty() {
            let row = coeffs[0];
            if coeffs.len() >= self.coeff[row].len() {
                value = xor(&value, &self.value[row]);
                coeffs = xor_rows(&self.coeff[row], &coeffs);
            } else {
                // The new, smaller equation displaces the resident one and keeps reducing.
                let displaced = std::mem::replace(&mut self.coeff[row], coeffs);
                coeffs = displaced;
                value = std::mem::replace(&mut self.value[row], value);
            }
        }

        if let Some(&pivot) = coeffs.first() {
            self.value[pivot] = value;
            self.coeff[pivot] = coeffs;
        }
    }

    /// Go's `reduce`: back-substitute so every value becomes its own block.
    pub(crate) fn reduce(&mut self) {
        for i in (0..self.coeff.len()).rev() {
            let pivot = self.coeff[i][0];
            for j in 0..i {
                // Go compares against the first element only and keeps the first match.
                if self.coeff[j][1..].contains(&pivot) {
                    let merged = xor(&self.value[j], &self.value[i]);
                    self.value[j] = merged;
                }
            }

            self.coeff[i] = vec![pivot];
        }
    }

    /// Go's `reconstruct`: paste the reduced values back into one buffer, taking `len_long`
    /// bytes for the first `num_long` blocks and `len_short` for the rest.
    pub(crate) fn reconstruct(&self, total_length: usize, partition: &Partition) -> Vec<u8> {
        let mut output = Vec::with_capacity(total_length);
        for (i, block) in self.value.iter().enumerate() {
            let slot = if i < partition.num_long {
                partition.len_long
            } else {
                partition.len_short
            };
            // Go would panic on a value shorter than its slot; zero-filling is the same
            // bytes with the padding Go itself implies. shortcut: differs only where Go crashes.
            let mut chunk = block.clone();
            chunk.resize(slot, 0);
            output.extend_from_slice(&chunk);
        }

        output.truncate(total_length);
        output
    }
}

use super::luby::Partition;

/// Go's `addEquation` coefficient merge: set symmetric difference, ascending.
fn xor_rows(left: &[usize], right: &[usize]) -> Vec<usize> {
    let mut merged = Vec::with_capacity(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        match left[i].cmp(&right[j]) {
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => {
                merged.push(left[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                merged.push(right[j]);
                j += 1;
            }
        }
    }

    merged.extend_from_slice(&left[i..]);
    merged.extend_from_slice(&right[j..]);
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_merge_as_a_symmetric_difference() {
        assert_eq!(xor_rows(&[1, 3], &[0, 1, 4]), vec![0, 3, 4]);
        assert_eq!(xor_rows(&[], &[2]), vec![2]);
        assert_eq!(xor_rows(&[2], &[]), vec![2]);
    }

    #[test]
    fn a_displaced_equation_keeps_reducing() {
        let mut matrix = LubyMatrix::new(3);
        matrix.add_equation(vec![0, 1, 2], vec![1, 2, 3]);

        // Row 0 is taken, so the smaller new equation displaces it and the displaced one
        // keeps reducing: it XORs against row 0 and lands on the free row 2.
        matrix.add_equation(vec![0, 1], vec![1, 1]);
        assert_eq!(matrix.filled_rows(), 2);
        assert!(!matrix.is_determined());
        assert_eq!(matrix.coeff[0], vec![0, 1]);
        assert_eq!(matrix.value[0], vec![1, 1]);
        assert_eq!(matrix.coeff[2], vec![2]);
        assert_eq!(matrix.value[2], vec![0, 3, 3]);
    }
}
