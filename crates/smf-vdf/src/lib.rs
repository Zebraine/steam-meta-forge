pub mod binary;
mod error;
pub mod monolithic;
mod reader;
pub mod store;
pub mod v42;
pub mod version;

pub use binary::{KeyEncoding, VdfMap, VdfValue, decode as decode_binary, encode as encode_binary};
pub use error::VdfError;
pub use monolithic::{MonolithicAppEntry, MonolithicAppInfo, MonolithicHeader, MonolithicStore};
pub use store::{AppInfoEntryContext, AppInfoStore};
pub use v42::{
    AppEntry, AppEntryInfo, AppPayload, Shard, ShardAppEntry, ShardHeader, V42Store,
    shard_filename, shard_index_for_app,
};
pub use version::{
    AppInfoSource, AppInfoVersion, MAGIC_V40, MAGIC_V41, MAGIC_V42, detect_appinfo_source,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests;
