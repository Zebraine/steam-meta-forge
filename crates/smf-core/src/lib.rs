pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_vdf() {
        assert_eq!(super::VERSION, smf_vdf::VERSION);
    }
}
