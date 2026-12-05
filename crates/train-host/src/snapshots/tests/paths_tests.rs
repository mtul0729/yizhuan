use std::path::Path;

use super::super::resolve_snapshot_db;

#[test]
fn explicit_db_wins_and_state_path_is_used_for_repo_seed() {
    let explicit = Path::new("/tmp/example-snapshots.db");
    assert_eq!(
        resolve_snapshot_db(Path::new("data/base"), Some(explicit)),
        explicit
    );

    let repo_seed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/base");
    let resolved = resolve_snapshot_db(&repo_seed, None);
    assert!(resolved.ends_with("train-transfer/data/snapshots.db"));
}
