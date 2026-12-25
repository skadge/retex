//! Work on every glyph of a font, shared out between threads.

use crate::Error;

/// `f` of every glyph number below `n`, in order (the first error if there
/// are any). A font with many glyphs is shared out between threads.
pub(crate) fn for_glyphs<T: Send>(
    n: u16,
    f: impl Fn(u16) -> Result<T, Error> + Sync,
) -> Result<Vec<T>, Error> {
    // More threads than this gain little.
    const THREADS: usize = 8;
    // Glyphs worth a thread.
    const SHARE: u16 = 128;
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(THREADS)
        .min(usize::from(n / SHARE));
    if threads < 2 || cfg!(target_family = "wasm") {
        return (0..n).map(f).collect();
    }
    let share = n.div_ceil(threads as u16);
    let run = |from: u16| -> Result<Vec<T>, Error> {
        (from..from.saturating_add(share).min(n)).map(&f).collect()
    };
    std::thread::scope(|s| {
        let parts: Vec<_> = (0..n)
            .step_by(usize::from(share))
            .map(|from| {
                (
                    from,
                    std::thread::Builder::new().spawn_scoped(s, move || run(from)),
                )
            })
            .collect();
        let mut out = Vec::with_capacity(usize::from(n));
        for (from, part) in parts {
            out.extend(match part {
                Ok(t) => t.join().unwrap_or_else(|p| std::panic::resume_unwind(p))?,
                // No thread to be had: here.
                Err(_) => run(from)?,
            });
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_in_order_and_first_error() {
        for n in [0, 1, 255, 256, 1000, u16::MAX] {
            let all = for_glyphs(n, Ok).unwrap();
            assert!(all.into_iter().eq(0..n));
        }
        let odd = |g: u16| match g {
            700 => Err(Error::Truncated),
            900 => Err(Error::Malformed("later")),
            _ => Ok(g),
        };
        let e = for_glyphs(1000, odd).unwrap_err();
        assert_eq!(format!("{e:?}"), format!("{:?}", Error::Truncated));
    }
}
