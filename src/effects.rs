use rand::{Rng, RngExt};

use crate::Error;

/// Repeats `iterations` random chunks of `chunk_size` bytes within `data`.
///
/// Each iteration picks a random offset in `[32, data.len() - chunk_size)` and
/// inserts between `min_repetitions` and `max_repetitions` (inclusive) copies
/// of the chunk at that offset. Offsets start at 32 so the AVI headers are
/// left intact.
pub fn repeat(
    data: &mut Vec<u8>,
    iterations: u32,
    chunk_size: u32,
    min_repetitions: u32,
    max_repetitions: u32,
) -> Result<(), Error> {
    let mut rng = rand::rng();
    repeat_with_rng(
        data,
        iterations,
        chunk_size,
        min_repetitions,
        max_repetitions,
        &mut rng,
    )
}

fn repeat_with_rng<R: Rng + ?Sized>(
    data: &mut Vec<u8>,
    iterations: u32,
    chunk_size: u32,
    min_repetitions: u32,
    max_repetitions: u32,
    rng: &mut R,
) -> Result<(), Error> {
    let iterations = iterations as usize;
    let chunk_size = chunk_size as usize;
    let min_repetitions = min_repetitions as usize;
    let max_repetitions = max_repetitions as usize;

    if iterations == 0 {
        return Ok(());
    }
    if min_repetitions > max_repetitions {
        return Err(Error::InvalidInput(format!(
            "minimum repetitions ({min_repetitions}) is greater than maximum repetitions ({max_repetitions})"
        )));
    }

    let len = data.len();
    // Random.Next(32, len - chunk_size) needs at least 32 bytes before the chunk.
    if len < chunk_size.saturating_add(32) {
        return Err(Error::InvalidInput(format!(
            "video data ({len} bytes) is too small for chunk size {chunk_size} (needs at least {} bytes)",
            chunk_size as u64 + 32
        )));
    }

    let repetitions: Vec<usize> = if min_repetitions == max_repetitions {
        vec![min_repetitions; iterations]
    } else {
        (0..iterations)
            .map(|_| rng.random_range(min_repetitions..=max_repetitions))
            .collect()
    };

    // Matches .NET's Random.Next(32, len - chunk_size): the upper bound is exclusive.
    let upper = len - chunk_size;
    let mut positions = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let position = if upper <= 32 {
            32
        } else {
            rng.random_range(32..upper)
        };
        positions.push(position);
    }
    positions.sort_unstable();

    let result = assemble(data, chunk_size, &positions, &repetitions)?;
    *data = result;
    Ok(())
}

fn assemble(
    data: &[u8],
    chunk_size: usize,
    positions: &[usize],
    repetitions: &[usize],
) -> Result<Vec<u8>, Error> {
    if positions.len() != repetitions.len() {
        return Err(Error::InvalidInput(
            "positions and repetitions must have the same length".to_string(),
        ));
    }

    let mut extra = 0usize;
    for &count in repetitions {
        let added = chunk_size
            .checked_mul(count)
            .ok_or_else(|| Error::InvalidInput("corruption output is too large".to_string()))?;
        extra = extra
            .checked_add(added)
            .ok_or_else(|| Error::InvalidInput("corruption output is too large".to_string()))?;
    }
    let total = data
        .len()
        .checked_add(extra)
        .ok_or_else(|| Error::InvalidInput("corruption output is too large".to_string()))?;

    let mut output = Vec::new();
    output.try_reserve_exact(total).map_err(|_| {
        Error::InvalidInput(format!(
            "not enough memory to allocate {total} bytes; lower the settings"
        ))
    })?;

    let mut last_end = 0usize;
    for (&position, &count) in positions.iter().zip(repetitions) {
        let chunk_end = position.checked_add(chunk_size).ok_or_else(|| {
            Error::InvalidInput(format!("chunk position {position} is out of bounds"))
        })?;
        if position < last_end || chunk_end > data.len() {
            return Err(Error::InvalidInput(format!(
                "chunk at position {position} with size {chunk_size} is out of bounds"
            )));
        }

        output.extend_from_slice(&data[last_end..position]);
        for _ in 0..count {
            output.extend_from_slice(&data[position..chunk_end]);
        }
        last_end = position;
    }
    output.extend_from_slice(&data[last_end..]);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn sample_data() -> Vec<u8> {
        (0..64u8).collect()
    }

    #[test]
    fn zero_iterations_leaves_data_unchanged() {
        let mut data = sample_data();
        let original = data.clone();
        repeat(&mut data, 0, 4, 1, 2).unwrap();
        assert_eq!(data, original);
    }

    #[test]
    fn rejects_inverted_repetition_range() {
        let mut data = sample_data();
        let error = repeat(&mut data, 1, 4, 5, 2).unwrap_err();
        assert!(matches!(error, Error::InvalidInput(_)));
        assert_eq!(data, sample_data());
    }

    #[test]
    fn rejects_chunk_that_does_not_fit_after_header() {
        let mut data: Vec<u8> = (0..40u8).collect();
        let original = data.clone();
        let error = repeat(&mut data, 1, 9, 1, 1).unwrap_err();
        assert!(matches!(error, Error::InvalidInput(_)));
        assert_eq!(data, original);
    }

    #[test]
    fn assemble_inserts_copies_at_sorted_positions() {
        let data = sample_data();
        // At 32: two copies of data[32..34]. At 35: one copy of data[35..37].
        let output = assemble(&data, 2, &[32, 35], &[2, 1]).unwrap();
        let mut expected = Vec::new();
        expected.extend_from_slice(&data[..32]);
        expected.extend_from_slice(&data[32..34]);
        expected.extend_from_slice(&data[32..34]);
        expected.extend_from_slice(&data[32..35]);
        expected.extend_from_slice(&data[35..37]);
        expected.extend_from_slice(&data[35..]);
        assert_eq!(output, expected);
        assert_eq!(output.len(), data.len() + 2 * 2 + 2);
    }

    #[test]
    fn assemble_supports_duplicate_positions() {
        let data = sample_data();
        let output = assemble(&data, 3, &[32, 32], &[1, 2]).unwrap();
        let mut expected = Vec::new();
        expected.extend_from_slice(&data[..32]);
        expected.extend_from_slice(&data[32..35]);
        expected.extend_from_slice(&data[32..35]);
        expected.extend_from_slice(&data[32..35]);
        expected.extend_from_slice(&data[32..]);
        assert_eq!(output, expected);
    }

    #[test]
    fn assemble_rejects_out_of_bounds_chunks() {
        let data = sample_data();
        let error = assemble(&data, 4, &[62], &[1]).unwrap_err();
        assert!(matches!(error, Error::InvalidInput(_)));
    }

    #[test]
    fn repeat_with_seeded_rng_grows_data_and_keeps_edges() {
        let mut data = sample_data();
        let mut rng = StdRng::seed_from_u64(42);
        repeat_with_rng(&mut data, 10, 4, 1, 3, &mut rng).unwrap();

        // 10 iterations, each adding between 1 and 3 chunks of 4 bytes.
        assert!(data.len() >= 64 + 10 * 4);
        assert!(data.len() <= 64 + 10 * 3 * 4);
        // Offsets start at 32, so the first 32 bytes are untouched.
        assert_eq!(&data[..32], &sample_data()[..32]);
        // The last valid offset is 59, so the final 5 original bytes always survive.
        assert!(data.ends_with(&sample_data()[59..]));
    }
}
