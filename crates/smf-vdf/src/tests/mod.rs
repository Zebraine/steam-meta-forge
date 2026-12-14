mod binary;
mod monolithic;
mod shard;
mod store;

#[test]
fn version_is_set() {
    assert!(!crate::VERSION.is_empty());
}
