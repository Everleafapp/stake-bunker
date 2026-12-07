//! Off-chain signer for tools and tests, from `leaf-wots` under this program's own key domain
//! ("everleaf/stake-bunker/v1/", fixed forever). Never compiled into the program.
//!
//! ONE USE PER LEAF: a leaf that signs two different digests leaks enough to forge a third.

pub use leaf_wots::signer::{Tree, TreeKey};

pub const KEY_DOMAIN: &str = "everleaf/stake-bunker/v1/";

pub fn tree_key(seed: [u8; 32], epoch: u32) -> TreeKey {
    TreeKey::new(KEY_DOMAIN, seed, 0, epoch)
}

pub fn pub_seed_of(seed: &[u8; 32]) -> [u8; 32] {
    leaf_wots::signer::pub_seed_of(KEY_DOMAIN, seed)
}
