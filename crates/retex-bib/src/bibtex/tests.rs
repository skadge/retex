//! Unit tests of whole runs on small inputs.

use super::*;
use crate::MemFiles;

#[test]
fn missing_aux_is_reported() {
    let files = MemFiles::new();
    assert_eq!(
        run("doc", &files, &Options::default()),
        Err(Error::NotFound("doc.aux".into()))
    );
}
