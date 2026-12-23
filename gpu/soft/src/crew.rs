//! Sharing rows among the crew.

use opos_gputypes::backend::Crew;

/// Bytes worth waking the crew for: about what one thread does in the time
/// a waking takes.
const WORTH: usize = 1 << 18;

/// Calls `work` once for each row, `bytes` long; on more than one thread when
/// they are much.
pub fn rows(crew: &dyn Crew, rows: usize, bytes: usize, work: &(dyn Fn(usize) + Sync)) {
    if crew.threads() == 1 || rows.saturating_mul(bytes) < WORTH {
        return (0..rows).for_each(work);
    }
    let bands = rows.min(crew.threads() * 4);
    crew.run(bands, &|i| (i * rows / bands..(i + 1) * rows / bands).for_each(work));
}
