//! Native integrity attestation (`one.me.callssdk.CallsSdkInitializer.initializeSessionSeed`)
//! reverse-engineered from `MAX.apk` (`libmax.so`).
//!
//! Algorithm:
//! - `h_sig = SHA256(sig_hash || seed_be_8 || device_id_utf8)`
//! - `h_dex = SHA256(dex_meta || seed_be_8 || device_id_utf8)`
//! - `h_so  = SHA256(so_meta  || seed_be_8 || device_id_utf8)`
//! - Output (96 bytes): `h_sig [0..32] || h_dex [32..64] || h_so [64..96]`

#[cfg(feature = "apk")]
pub mod apk;

use sha2::{Digest, Sha256};
use thiserror::Error;

/// Exact output length of `CallsSdkInitializer.initializeSessionSeed` (`0x60` bytes).
pub const SESSION_SEED_OUTPUT_LEN: usize = 96;

/// Size limit passed by `libmax.so` to `calculateMeta(ctx, ".dex", 20, false)`.
pub const DEX_META_SIZE_LIMIT: i32 = 20;

/// Size limit passed by `libmax.so` to `calculateMeta(ctx, ".so", -1, true)`.
pub const SO_META_SIZE_LIMIT: i32 = -1;

/// Latest built-in MAX Android version for integrity baselines.
pub const LATEST_MAX_VERSION: &str = "26.46.1";

/// Precomputed SHA-256 of the X.509 DER signing certificate in `MAX.apk` 26.43.0 (build 6941).
pub const MAX_26_43_0_SIG_HASH: [u8; 32] = [
    0x16, 0x84, 0x41, 0x40, 0x33, 0xeb, 0x26, 0x3e, 0x2c, 0x61, 0x5f, 0x8b, 0x7d, 0xf5, 0xed, 0x87,
    0x93, 0x85, 0x0a, 0x07, 0x65, 0x63, 0x04, 0x99, 0x7f, 0xbf, 0x07, 0xe9, 0xe2, 0x1e, 0x1e, 0x93,
];

/// Precomputed `calculateMeta(ctx, ".dex", 20, false)` for `MAX.apk` 26.43.0 (build 6941).
pub const MAX_26_43_0_DEX_META: [u8; 32] = [
    0x95, 0xe3, 0x8e, 0x4d, 0x39, 0x36, 0xd3, 0x2c, 0x0f, 0x23, 0x0f, 0xd0, 0x5a, 0x31, 0xa0, 0xd0,
    0xc5, 0x39, 0x0e, 0x90, 0xa8, 0x17, 0x6e, 0x72, 0x51, 0x80, 0x1f, 0x72, 0x92, 0x67, 0x37, 0xb5,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX.apk` 26.43.0 (`arm64-v8a`).
pub const MAX_26_43_0_SO_META_ARM64_V8A: [u8; 32] = [
    0xc2, 0xba, 0x93, 0xa9, 0xc6, 0x96, 0xb1, 0x40, 0x04, 0x56, 0x95, 0xc5, 0xde, 0xca, 0xe2, 0xfc,
    0x75, 0x3c, 0xdc, 0x84, 0x41, 0xe4, 0xc5, 0x1a, 0xe5, 0xfb, 0x79, 0x8e, 0x8f, 0x34, 0xeb, 0xfa,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX.apk` 26.43.0 (`armeabi-v7a`).
pub const MAX_26_43_0_SO_META_ARMEABI_V7A: [u8; 32] = [
    0xfb, 0xec, 0x95, 0x4c, 0x4c, 0x1d, 0x42, 0x61, 0xfc, 0x0a, 0xc8, 0x2d, 0x39, 0xac, 0x42, 0xa9,
    0xac, 0xe1, 0x58, 0x7f, 0x3d, 0x03, 0xad, 0x50, 0xe6, 0x76, 0x34, 0xe7, 0x6b, 0x4d, 0x83, 0x74,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX.apk` 26.43.0 (`x86_64`).
pub const MAX_26_43_0_SO_META_X86_64: [u8; 32] = [
    0x79, 0x19, 0x25, 0x9b, 0xc6, 0x64, 0xfa, 0x52, 0x17, 0x02, 0x9d, 0xee, 0x21, 0x10, 0xdc, 0x0a,
    0xce, 0x28, 0x9d, 0x08, 0x1e, 0x32, 0x57, 0xba, 0xc4, 0x68, 0xd3, 0xbc, 0xb2, 0x9a, 0x89, 0x2b,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX.apk` 26.43.0 (`x86`).
pub const MAX_26_43_0_SO_META_X86: [u8; 32] = [
    0x69, 0x19, 0xa5, 0xfc, 0xd8, 0x0e, 0x56, 0x93, 0xc1, 0x52, 0xc2, 0x8b, 0x75, 0x23, 0x22, 0x9b,
    0x8c, 0x28, 0xe7, 0xdd, 0x6b, 0x55, 0xa9, 0x4f, 0x74, 0x77, 0xc2, 0x93, 0x84, 0x63, 0x35, 0x7a,
];

/// Precomputed SHA-256 of the X.509 DER signing certificate in `MAX (1).apk` 26.44.0 (build 6948).
pub const MAX_26_44_0_SIG_HASH: [u8; 32] = MAX_26_43_0_SIG_HASH;

/// Precomputed `calculateMeta(ctx, ".dex", 20, false)` for `MAX (1).apk` 26.44.0 (build 6948).
pub const MAX_26_44_0_DEX_META: [u8; 32] = [
    0x2f, 0x03, 0x9d, 0x2f, 0xf3, 0x6d, 0xbd, 0xdb, 0x6b, 0x84, 0xf5, 0x42, 0x56, 0xec, 0x78, 0xe1,
    0x68, 0xd9, 0x96, 0x51, 0xd0, 0x7c, 0xfb, 0xd8, 0x29, 0x5d, 0x3e, 0x86, 0x44, 0x9a, 0xd6, 0xe1,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX (1).apk` 26.44.0 (`arm64-v8a`).
pub const MAX_26_44_0_SO_META_ARM64_V8A: [u8; 32] = [
    0xfb, 0xdc, 0x98, 0xbc, 0xc4, 0xc5, 0x58, 0xa0, 0xf1, 0xc9, 0xf6, 0x28, 0xaf, 0x85, 0x10, 0xde,
    0x03, 0x50, 0x7c, 0x71, 0xf3, 0x61, 0x1b, 0x31, 0xc1, 0x21, 0x36, 0xef, 0x5d, 0x33, 0x66, 0x85,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX (1).apk` 26.44.0 (`armeabi-v7a`).
pub const MAX_26_44_0_SO_META_ARMEABI_V7A: [u8; 32] = [
    0x97, 0xcf, 0xeb, 0xb2, 0xc4, 0xef, 0xbe, 0xee, 0x17, 0x9a, 0xb8, 0xb0, 0xda, 0xb3, 0xaf, 0x5e,
    0xaf, 0xda, 0xad, 0xe4, 0x35, 0x5e, 0x71, 0xe1, 0x95, 0x34, 0x19, 0xb3, 0xcb, 0x99, 0xf8, 0xd9,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX (1).apk` 26.44.0 (`x86_64`).
pub const MAX_26_44_0_SO_META_X86_64: [u8; 32] = [
    0x99, 0xba, 0x3a, 0xd8, 0x02, 0xe2, 0xfd, 0x22, 0x70, 0xeb, 0xe6, 0x9c, 0x26, 0x9e, 0x83, 0xaa,
    0x70, 0x8d, 0xf4, 0xf3, 0xd8, 0x6f, 0x3c, 0x78, 0xf6, 0xa8, 0x89, 0x17, 0x9b, 0xf0, 0x5d, 0x01,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX (1).apk` 26.44.0 (`x86`).
pub const MAX_26_44_0_SO_META_X86: [u8; 32] = [
    0x55, 0x6d, 0x01, 0x25, 0x76, 0x8c, 0xce, 0xf3, 0x8e, 0xb8, 0x41, 0x50, 0x2a, 0xf1, 0xb1, 0xb5,
    0xca, 0x18, 0x3f, 0xea, 0x6d, 0x30, 0xdf, 0x71, 0x81, 0xe2, 0x1e, 0xd4, 0xca, 0x8d, 0x43, 0x00,
];

/// Precomputed SHA-256 of the X.509 DER signing certificate in `MAX 2.44.1.apk` 26.44.1 (build 6954).
pub const MAX_26_44_1_SIG_HASH: [u8; 32] = MAX_26_44_0_SIG_HASH;

/// Precomputed `calculateMeta(ctx, ".dex", 20, false)` for `MAX 2.44.1.apk` 26.44.1 (build 6954).
pub const MAX_26_44_1_DEX_META: [u8; 32] = [
    0x2a, 0xad, 0xc7, 0xce, 0x55, 0x7b, 0x7f, 0x18, 0xd9, 0xac, 0x5b, 0xbe, 0x6a, 0x70, 0x25, 0xdb,
    0x03, 0xa8, 0xb0, 0x98, 0x15, 0xb4, 0x21, 0x37, 0xa2, 0x2d, 0x4a, 0xc1, 0xed, 0xd8, 0xb1, 0x15,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 2.44.1.apk` 26.44.1 (`arm64-v8a`).
pub const MAX_26_44_1_SO_META_ARM64_V8A: [u8; 32] = [
    0x47, 0xc8, 0x19, 0x0b, 0xeb, 0x57, 0x7e, 0xf7, 0x4f, 0xec, 0xfc, 0x9d, 0x69, 0x90, 0x8f, 0x79,
    0x2a, 0xa6, 0x56, 0x06, 0x03, 0x3d, 0xf8, 0xe7, 0x3a, 0x7c, 0xeb, 0xcb, 0xe8, 0x86, 0xc9, 0x21,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 2.44.1.apk` 26.44.1 (`armeabi-v7a`).
pub const MAX_26_44_1_SO_META_ARMEABI_V7A: [u8; 32] = [
    0xb6, 0xbf, 0x1b, 0x42, 0xb2, 0x74, 0x17, 0x21, 0x64, 0x47, 0xeb, 0xe8, 0x92, 0x7b, 0x30, 0x4a,
    0x62, 0x9e, 0x32, 0x1c, 0xc8, 0x70, 0x61, 0xf6, 0x13, 0xe4, 0x7c, 0xac, 0x20, 0x49, 0x29, 0x37,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 2.44.1.apk` 26.44.1 (`x86_64`).
pub const MAX_26_44_1_SO_META_X86_64: [u8; 32] = [
    0x73, 0xaf, 0xca, 0x8b, 0xfe, 0x6b, 0x1e, 0x99, 0x37, 0x49, 0xbc, 0x0d, 0xfe, 0x99, 0x90, 0x5b,
    0x6d, 0xff, 0x9a, 0xed, 0x10, 0xf5, 0x5a, 0xdd, 0x95, 0x38, 0xbc, 0x8d, 0x06, 0x20, 0x95, 0x96,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 2.44.1.apk` 26.44.1 (`x86`).
pub const MAX_26_44_1_SO_META_X86: [u8; 32] = [
    0xa5, 0x78, 0xd0, 0xc8, 0x16, 0x0b, 0x2c, 0x31, 0x7b, 0xa1, 0x3b, 0x01, 0x50, 0x9c, 0x7a, 0xd7,
    0x64, 0xaa, 0x10, 0x83, 0x16, 0x68, 0xd2, 0x79, 0x01, 0xbd, 0x58, 0x1a, 0xe3, 0x8b, 0x19, 0xa7,
];

/// Precomputed SHA-256 of the X.509 DER signing certificate in `MAX 26.45.0.apk` 26.45.0 (build 6960).
pub const MAX_26_45_0_SIG_HASH: [u8; 32] = MAX_26_44_1_SIG_HASH;

/// Precomputed `calculateMeta(ctx, ".dex", 20, false)` for `MAX 26.45.0.apk` 26.45.0 (build 6960).
pub const MAX_26_45_0_DEX_META: [u8; 32] = [
    0x67, 0x52, 0x58, 0xd5, 0xa3, 0x9d, 0xd1, 0x59, 0xbd, 0x84, 0xfa, 0x8, 0xbb, 0xbb, 0x82, 0x66,
    0x38, 0x71, 0x75, 0x15, 0x32, 0x8a, 0xfe, 0x61, 0x1d, 0xf6, 0x21, 0x52, 0x18, 0xbc, 0xa7, 0xf2,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.45.0.apk` 26.45.0 (`arm64-v8a`).
pub const MAX_26_45_0_SO_META_ARM64_V8A: [u8; 32] = [
    0xc7, 0x86, 0xc1, 0xcc, 0x1d, 0xa1, 0x82, 0xd8, 0x77, 0x6, 0x63, 0xd7, 0x84, 0x91, 0x54, 0x32,
    0x84, 0x78, 0x21, 0xef, 0x81, 0x1, 0xcf, 0x3b, 0xc4, 0xcd, 0x9f, 0xe, 0xef, 0xfd, 0x57, 0x89,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.45.0.apk` 26.45.0 (`armeabi-v7a`).
pub const MAX_26_45_0_SO_META_ARMEABI_V7A: [u8; 32] = [
    0x94, 0x12, 0xac, 0x2b, 0xfc, 0x2b, 0xc, 0xdf, 0x5, 0x81, 0xc9, 0xde, 0xd0, 0xdc, 0xe8, 0x6,
    0xd6, 0x76, 0x4c, 0x9e, 0x90, 0x53, 0x39, 0x23, 0x72, 0xe8, 0x13, 0xda, 0xb0, 0xc0, 0x3f, 0x58,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.45.0.apk` 26.45.0 (`x86_64`).
pub const MAX_26_45_0_SO_META_X86_64: [u8; 32] = [
    0x38, 0xe8, 0xe8, 0x6b, 0xb5, 0xa6, 0xd4, 0x79, 0x7a, 0xf, 0x15, 0xd, 0x5d, 0xbb, 0x8, 0x8b,
    0x99, 0xf0, 0xe8, 0xc0, 0x98, 0xb3, 0x4b, 0x57, 0xe1, 0xed, 0xa9, 0xb2, 0x8f, 0xb6, 0xfd, 0x28,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.45.0.apk` 26.45.0 (`x86`).
pub const MAX_26_45_0_SO_META_X86: [u8; 32] = [
    0xbb, 0x6b, 0x35, 0x5c, 0x5, 0xb8, 0x3b, 0x4e, 0x7, 0xd8, 0x31, 0x90, 0x94, 0x24, 0xe4, 0xac,
    0x61, 0x84, 0xc1, 0xa, 0x96, 0x20, 0x43, 0x2f, 0xc5, 0x7a, 0x68, 0xb2, 0x81, 0x0, 0x50, 0xf5,
];

/// Precomputed SHA-256 of the X.509 DER signing certificate in `MAX 26.46.0.apk` 26.46.0 (build 6964).
pub const MAX_26_46_0_SIG_HASH: [u8; 32] = MAX_26_45_0_SIG_HASH;

/// Precomputed `calculateMeta(ctx, ".dex", 20, false)` for `MAX 26.46.0.apk` 26.46.0 (build 6964).
pub const MAX_26_46_0_DEX_META: [u8; 32] = [
    0x46, 0xf6, 0x85, 0x1b, 0x55, 0xe7, 0xde, 0x70, 0xb0, 0x98, 0x30, 0x3f, 0x50, 0x85, 0x92, 0x6f,
    0x23, 0xdd, 0xa3, 0xee, 0xc9, 0x65, 0x98, 0xec, 0x69, 0xfd, 0x9c, 0xb0, 0xef, 0x74, 0x5f, 0xe9,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.0.apk` 26.46.0 (`arm64-v8a`).
pub const MAX_26_46_0_SO_META_ARM64_V8A: [u8; 32] = [
    0xd6, 0x98, 0xb9, 0x64, 0xb0, 0xf2, 0x5b, 0xe8, 0xed, 0x46, 0x91, 0xec, 0xdf, 0x9e, 0xce, 0x55,
    0x86, 0x74, 0x43, 0x6c, 0x54, 0x48, 0x59, 0x07, 0xb1, 0xb8, 0x55, 0x1d, 0xc8, 0xeb, 0x92, 0x95,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.0.apk` 26.46.0 (`armeabi-v7a`).
pub const MAX_26_46_0_SO_META_ARMEABI_V7A: [u8; 32] = [
    0xc7, 0xfa, 0x7a, 0x14, 0x5b, 0x25, 0xd2, 0x77, 0x22, 0x19, 0x24, 0x2a, 0x3c, 0x1a, 0xaa, 0x90,
    0x9b, 0x1c, 0x10, 0xe5, 0x9e, 0x28, 0x46, 0xdd, 0x93, 0x2d, 0xbc, 0x20, 0x8b, 0x55, 0x8f, 0xb3,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.0.apk` 26.46.0 (`x86_64`).
pub const MAX_26_46_0_SO_META_X86_64: [u8; 32] = [
    0xd5, 0x5e, 0x3b, 0xa7, 0xfa, 0xf8, 0x69, 0x6f, 0x91, 0x6d, 0xde, 0x6c, 0xa6, 0x49, 0x84, 0x4d,
    0x63, 0x73, 0x5f, 0xf5, 0x9a, 0x3c, 0x66, 0x96, 0x32, 0xa3, 0xeb, 0x53, 0xf4, 0xfa, 0x47, 0xc3,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.0.apk` 26.46.0 (`x86`).
pub const MAX_26_46_0_SO_META_X86: [u8; 32] = [
    0xc5, 0x56, 0xec, 0xbd, 0xea, 0x22, 0x2a, 0xaf, 0xff, 0xb3, 0xcb, 0x65, 0x07, 0x4e, 0x5b, 0xb3,
    0x7b, 0xef, 0xf2, 0xd8, 0x73, 0xc2, 0xc6, 0xe6, 0x47, 0xe4, 0xc7, 0x13, 0xf1, 0x2a, 0xe0, 0xab,
];

/// Precomputed SHA-256 of the X.509 DER signing certificate in `MAX 26.46.1.apk` 26.46.1 (build 6968).
pub const MAX_26_46_1_SIG_HASH: [u8; 32] = MAX_26_46_0_SIG_HASH;

/// Precomputed `calculateMeta(ctx, ".dex", 20, false)` for `MAX 26.46.1.apk` 26.46.1 (build 6968).
pub const MAX_26_46_1_DEX_META: [u8; 32] = [
    0xe6, 0x39, 0x2a, 0x8f, 0xf7, 0x2a, 0x65, 0x15, 0x5a, 0xef, 0x61, 0x12, 0xca, 0xfe, 0xb2, 0x2e,
    0xd8, 0x0b, 0x8c, 0x90, 0x25, 0xa2, 0x4c, 0x3e, 0xe1, 0x29, 0x8e, 0xb9, 0xe4, 0xbe, 0xba, 0x1a,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.1.apk` 26.46.1 (`arm64-v8a`).
pub const MAX_26_46_1_SO_META_ARM64_V8A: [u8; 32] = [
    0x3a, 0x43, 0x70, 0x08, 0x08, 0x0d, 0xf6, 0xe0, 0xea, 0x7b, 0xa7, 0xbd, 0xd6, 0x06, 0xf5, 0x15,
    0xa1, 0xe5, 0x61, 0x0c, 0x13, 0xce, 0xf1, 0xc3, 0xee, 0x81, 0x68, 0x8d, 0xa0, 0xdf, 0xd7, 0xfc,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.1.apk` 26.46.1 (`armeabi-v7a`).
pub const MAX_26_46_1_SO_META_ARMEABI_V7A: [u8; 32] = [
    0xbe, 0x76, 0x58, 0xad, 0x93, 0x19, 0x1d, 0x0e, 0xde, 0x8a, 0x44, 0x1e, 0x1d, 0xe7, 0xd7, 0x43,
    0x39, 0xf3, 0x97, 0xf0, 0x72, 0xe9, 0x11, 0x36, 0xc1, 0x02, 0x4f, 0xd2, 0xc2, 0xac, 0x49, 0xfa,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.1.apk` 26.46.1 (`x86_64`).
pub const MAX_26_46_1_SO_META_X86_64: [u8; 32] = [
    0x99, 0x66, 0x3c, 0x5e, 0x0f, 0x8c, 0x0a, 0x31, 0x13, 0x06, 0xb9, 0xcf, 0x00, 0x52, 0x38, 0xfc,
    0xf7, 0x1b, 0x2c, 0xea, 0x33, 0x62, 0xb2, 0xce, 0x2c, 0x66, 0x96, 0x2f, 0x24, 0xea, 0x7e, 0xc8,
];

/// Precomputed `calculateMeta(ctx, ".so", -1, true)` for `MAX 26.46.1.apk` 26.46.1 (`x86`).
pub const MAX_26_46_1_SO_META_X86: [u8; 32] = [
    0x75, 0x22, 0xba, 0x7b, 0x50, 0x21, 0xe6, 0x9b, 0x38, 0x52, 0xf4, 0x2f, 0x63, 0x0e, 0xac, 0xe8,
    0x52, 0x97, 0x3a, 0x31, 0xde, 0x7b, 0x6d, 0x69, 0x45, 0x11, 0x86, 0x78, 0x25, 0xf5, 0x65, 0x3f,
];

#[derive(Debug, Error)]
pub enum IntegrityError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[cfg(feature = "apk")]
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("invalid APK structure: {0}")]
    InvalidApk(&'static str),
    #[error("no APK Signature Scheme v2/v3 signing block or certificates found")]
    MissingSignature,
}

/// Static APK digests required to compute `initializeSessionSeed` without touching disk per call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegrityBaseline {
    /// `SHA256(cert_0_der || ... || cert_k_der)` (`libmax.so` `0x84470`).
    pub sig_hash: [u8; 32],
    /// `calculateMeta(ctx, ".dex", 20, false)`.
    pub dex_meta: [u8; 32],
    /// `calculateMeta(ctx, ".so", -1, true)` for the target Android ABI.
    pub so_meta: [u8; 32],
}

impl IntegrityBaseline {
    /// Built-in baseline for `MAX.apk` 26.43.0 (build 6941) matching the requested Android ABI.
    pub fn for_max_26_43_0(abi: &str) -> Option<Self> {
        let so_meta = match abi {
            "arm64-v8a" => MAX_26_43_0_SO_META_ARM64_V8A,
            "armeabi-v7a" => MAX_26_43_0_SO_META_ARMEABI_V7A,
            "x86_64" => MAX_26_43_0_SO_META_X86_64,
            "x86" => MAX_26_43_0_SO_META_X86,
            _ => return None,
        };
        Some(Self {
            sig_hash: MAX_26_43_0_SIG_HASH,
            dex_meta: MAX_26_43_0_DEX_META,
            so_meta,
        })
    }

    /// Baseline for `MAX.apk` 26.43.0 (build 6941), `arm64-v8a`.
    pub const fn max_26_43_0_arm64() -> Self {
        Self {
            sig_hash: MAX_26_43_0_SIG_HASH,
            dex_meta: MAX_26_43_0_DEX_META,
            so_meta: MAX_26_43_0_SO_META_ARM64_V8A,
        }
    }

    /// Built-in baseline for `MAX 2.44.0.apk` 26.44.0 (build 6948) matching the requested Android ABI.
    pub fn for_max_26_44_0(abi: &str) -> Option<Self> {
        let so_meta = match abi {
            "arm64-v8a" => MAX_26_44_0_SO_META_ARM64_V8A,
            "armeabi-v7a" => MAX_26_44_0_SO_META_ARMEABI_V7A,
            "x86_64" => MAX_26_44_0_SO_META_X86_64,
            "x86" => MAX_26_44_0_SO_META_X86,
            _ => return None,
        };
        Some(Self {
            sig_hash: MAX_26_44_0_SIG_HASH,
            dex_meta: MAX_26_44_0_DEX_META,
            so_meta,
        })
    }

    /// Baseline for `MAX 2.44.0.apk` 26.44.0 (build 6948), `arm64-v8a`.
    pub const fn max_26_44_0_arm64() -> Self {
        Self {
            sig_hash: MAX_26_44_0_SIG_HASH,
            dex_meta: MAX_26_44_0_DEX_META,
            so_meta: MAX_26_44_0_SO_META_ARM64_V8A,
        }
    }

    /// Built-in baseline for `MAX 2.44.1.apk` 26.44.1 (build 6954) matching the requested Android ABI.
    pub fn for_max_26_44_1(abi: &str) -> Option<Self> {
        let so_meta = match abi {
            "arm64-v8a" => MAX_26_44_1_SO_META_ARM64_V8A,
            "armeabi-v7a" => MAX_26_44_1_SO_META_ARMEABI_V7A,
            "x86_64" => MAX_26_44_1_SO_META_X86_64,
            "x86" => MAX_26_44_1_SO_META_X86,
            _ => return None,
        };
        Some(Self {
            sig_hash: MAX_26_44_1_SIG_HASH,
            dex_meta: MAX_26_44_1_DEX_META,
            so_meta,
        })
    }

    /// Baseline (`MAX 2.44.1.apk` 26.44.1, `arm64-v8a`).
    pub const fn max_26_44_1_arm64() -> Self {
        Self {
            sig_hash: MAX_26_44_1_SIG_HASH,
            dex_meta: MAX_26_44_1_DEX_META,
            so_meta: MAX_26_44_1_SO_META_ARM64_V8A,
        }
    }

    /// Built-in baseline for `MAX 26.45.0.apk` 26.45.0 (build 6960) matching the requested Android ABI.
    pub fn for_max_26_45_0(abi: &str) -> Option<Self> {
        let so_meta = match abi {
            "arm64-v8a" => MAX_26_45_0_SO_META_ARM64_V8A,
            "armeabi-v7a" => MAX_26_45_0_SO_META_ARMEABI_V7A,
            "x86_64" => MAX_26_45_0_SO_META_X86_64,
            "x86" => MAX_26_45_0_SO_META_X86,
            _ => return None,
        };
        Some(Self {
            sig_hash: MAX_26_45_0_SIG_HASH,
            dex_meta: MAX_26_45_0_DEX_META,
            so_meta,
        })
    }

    /// Baseline for `MAX 26.45.0.apk` 26.45.0 (build 6960), `arm64-v8a`.
    pub const fn max_26_45_0_arm64() -> Self {
        Self {
            sig_hash: MAX_26_45_0_SIG_HASH,
            dex_meta: MAX_26_45_0_DEX_META,
            so_meta: MAX_26_45_0_SO_META_ARM64_V8A,
        }
    }

    /// Built-in baseline for `MAX 26.46.0.apk` 26.46.0 (build 6964) matching the requested Android ABI.
    pub fn for_max_26_46_0(abi: &str) -> Option<Self> {
        let so_meta = match abi {
            "arm64-v8a" => MAX_26_46_0_SO_META_ARM64_V8A,
            "armeabi-v7a" => MAX_26_46_0_SO_META_ARMEABI_V7A,
            "x86_64" => MAX_26_46_0_SO_META_X86_64,
            "x86" => MAX_26_46_0_SO_META_X86,
            _ => return None,
        };
        Some(Self {
            sig_hash: MAX_26_46_0_SIG_HASH,
            dex_meta: MAX_26_46_0_DEX_META,
            so_meta,
        })
    }

    /// Baseline for `MAX 26.46.0.apk` 26.46.0 (build 6964), `arm64-v8a`.
    pub const fn max_26_46_0_arm64() -> Self {
        Self {
            sig_hash: MAX_26_46_0_SIG_HASH,
            dex_meta: MAX_26_46_0_DEX_META,
            so_meta: MAX_26_46_0_SO_META_ARM64_V8A,
        }
    }

    /// Built-in baseline for `MAX 26.46.1.apk` 26.46.1 (build 6968) matching the requested Android ABI.
    pub fn for_max_26_46_1(abi: &str) -> Option<Self> {
        let so_meta = match abi {
            "arm64-v8a" => MAX_26_46_1_SO_META_ARM64_V8A,
            "armeabi-v7a" => MAX_26_46_1_SO_META_ARMEABI_V7A,
            "x86_64" => MAX_26_46_1_SO_META_X86_64,
            "x86" => MAX_26_46_1_SO_META_X86,
            _ => return None,
        };
        Some(Self {
            sig_hash: MAX_26_46_1_SIG_HASH,
            dex_meta: MAX_26_46_1_DEX_META,
            so_meta,
        })
    }

    /// Baseline matching `UserAgent::default_android()` (`MAX 26.46.1.apk` 26.46.1, `arm64-v8a`).
    pub const fn max_26_46_1_arm64() -> Self {
        Self {
            sig_hash: MAX_26_46_1_SIG_HASH,
            dex_meta: MAX_26_46_1_DEX_META,
            so_meta: MAX_26_46_1_SO_META_ARM64_V8A,
        }
    }

    /// Look up a built-in baseline for a specific `appVersion` and Android ABI.
    pub fn for_app_version(app_version: &str, abi: &str) -> Option<Self> {
        match app_version {
            "26.43.0" => Self::for_max_26_43_0(abi),
            "26.44.0" => Self::for_max_26_44_0(abi),
            "26.44.1" => Self::for_max_26_44_1(abi),
            "26.45.0" => Self::for_max_26_45_0(abi),
            "26.46.0" => Self::for_max_26_46_0(abi),
            "26.46.1" => Self::for_max_26_46_1(abi),
            _ => None,
        }
    }

    /// Built-in baseline for the latest supported MAX version (`26.46.1`) and ABI.
    pub fn latest_for_abi(abi: &str) -> Option<Self> {
        Self::for_max_26_46_1(abi)
    }

    /// Built-in `arm64-v8a` baseline for the latest supported MAX version (`26.46.1`).
    pub const fn latest_arm64() -> Self {
        Self::max_26_46_1_arm64()
    }

    /// Compute a baseline directly from an APK file on disk for the given ABI (e.g. `"arm64-v8a"`).
    #[cfg(feature = "apk")]
    pub fn from_apk(
        apk_path: impl AsRef<std::path::Path>,
        abi: &str,
    ) -> Result<Self, IntegrityError> {
        apk::baseline_from_apks(apk_path.as_ref(), &[], abi)
    }

    /// Compute a baseline from a base APK plus optional split APKs (matching `splitSourceDirs`).
    #[cfg(feature = "apk")]
    pub fn from_apks(
        base_apk: impl AsRef<std::path::Path>,
        split_apks: &[std::path::PathBuf],
        abi: &str,
    ) -> Result<Self, IntegrityError> {
        apk::baseline_from_apks(base_apk.as_ref(), split_apks, abi)
    }

    /// Compute the 96-byte `initializeSessionSeed` attestation blob from `callsSeed` (`i64`)
    /// and `deviceId` (UTF-8 string), matching `defpackage/l2a.java` + `libmax.so` (`0x84110`).
    pub fn compute_session_seed(
        &self,
        calls_seed: i64,
        device_id: &str,
    ) -> [u8; SESSION_SEED_OUTPUT_LEN] {
        self.compute_session_seed_raw(&calls_seed.to_be_bytes(), device_id.as_bytes())
    }

    /// Raw byte-level equivalent of `CallsSdkInitializer.initializeSessionSeed(ctx, seed, deviceId)`.
    ///
    /// Note: although `libmax.so` computes `h_sig`, then `h_so`, then `h_dex`,
    /// it concatenates them in the order `h_sig || h_dex || h_so`.
    pub fn compute_session_seed_raw(
        &self,
        seed_bytes: &[u8],
        device_id_bytes: &[u8],
    ) -> [u8; SESSION_SEED_OUTPUT_LEN] {
        let h_sig = sha256_concat(&self.sig_hash, seed_bytes, device_id_bytes);
        let h_dex = sha256_concat(&self.dex_meta, seed_bytes, device_id_bytes);
        let h_so = sha256_concat(&self.so_meta, seed_bytes, device_id_bytes);

        let mut out = [0u8; SESSION_SEED_OUTPUT_LEN];
        out[0..32].copy_from_slice(&h_sig);
        out[32..64].copy_from_slice(&h_dex);
        out[64..96].copy_from_slice(&h_so);
        out
    }
}

impl Default for IntegrityBaseline {
    fn default() -> Self {
        Self::latest_arm64()
    }
}

fn sha256_concat(meta: &[u8; 32], seed: &[u8], device_id: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(meta);
    hasher.update(seed);
    hasher.update(device_id);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            use std::fmt::Write;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }

    #[test]
    fn session_seed_output_order_is_sig_dex_so() {
        let baseline = IntegrityBaseline {
            sig_hash: [0x11; 32],
            dex_meta: [0x22; 32],
            so_meta: [0x33; 32],
        };
        let seed: i64 = 0x0102_0304_0506_0708;
        let device_id = "00000000-0000-4000-8000-000000000001";

        let out = baseline.compute_session_seed(seed, device_id);
        assert_eq!(out.len(), 96);

        let expected_sig = sha256_concat(&[0x11; 32], &seed.to_be_bytes(), device_id.as_bytes());
        let expected_dex = sha256_concat(&[0x22; 32], &seed.to_be_bytes(), device_id.as_bytes());
        let expected_so = sha256_concat(&[0x33; 32], &seed.to_be_bytes(), device_id.as_bytes());

        assert_eq!(&out[0..32], &expected_sig);
        assert_eq!(&out[32..64], &expected_dex);
        assert_eq!(&out[64..96], &expected_so);
    }

    #[test]
    fn builtin_constants_match_known_hex_digests() {
        let b = IntegrityBaseline::for_max_26_43_0("arm64-v8a").unwrap();
        assert_eq!(
            to_hex(&b.sig_hash),
            "1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93"
        );
        assert_eq!(
            to_hex(&b.dex_meta),
            "95e38e4d3936d32c0f230fd05a31a0d0c5390e90a8176e7251801f72926737b5"
        );
        assert_eq!(
            to_hex(&b.so_meta),
            "c2ba93a9c696b140045695c5decae2fc753cdc8441e4c51ae5fb798e8f34ebfa"
        );
        assert!(IntegrityBaseline::for_max_26_43_0("mips").is_none());

        let b44 = IntegrityBaseline::for_max_26_44_0("arm64-v8a").unwrap();
        assert_eq!(
            to_hex(&b44.sig_hash),
            "1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93"
        );
        assert_eq!(
            to_hex(&b44.dex_meta),
            "2f039d2ff36dbddb6b84f54256ec78e168d99651d07cfbd8295d3e86449ad6e1"
        );
        assert_eq!(
            to_hex(&b44.so_meta),
            "fbdc98bcc4c558a0f1c9f628af8510de03507c71f3611b31c12136ef5d336685"
        );
        assert_eq!(
            IntegrityBaseline::for_app_version("26.44.0", "arm64-v8a"),
            Some(b44)
        );
        assert_eq!(
            IntegrityBaseline::for_app_version("26.43.0", "arm64-v8a"),
            Some(b)
        );

        let b44_1 = IntegrityBaseline::for_max_26_44_1("arm64-v8a").unwrap();
        assert_eq!(
            to_hex(&b44_1.sig_hash),
            "1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93"
        );
        assert_eq!(
            to_hex(&b44_1.dex_meta),
            "2aadc7ce557b7f18d9ac5bbe6a7025db03a8b09815b42137a22d4ac1edd8b115"
        );
        assert_eq!(
            to_hex(&b44_1.so_meta),
            "47c8190beb577ef74fecfc9d69908f792aa65606033df8e73a7cebcbe886c921"
        );
        assert_eq!(
            IntegrityBaseline::for_app_version("26.44.1", "arm64-v8a"),
            Some(b44_1)
        );
        let b45 = IntegrityBaseline::for_max_26_45_0("arm64-v8a").unwrap();
        assert_eq!(
            to_hex(&b45.dex_meta),
            "675258d5a39dd159bd84fa08bbbb826638717515328afe611df6215218bca7f2"
        );
        assert_eq!(
            to_hex(&b45.so_meta),
            "c786c1cc1da182d8770663d784915432847821ef8101cf3bc4cd9f0eeffd5789"
        );
        assert_eq!(
            IntegrityBaseline::for_app_version("26.45.0", "arm64-v8a"),
            Some(b45)
        );
        let b46 = IntegrityBaseline::for_max_26_46_0("arm64-v8a").unwrap();
        assert_eq!(
            to_hex(&b46.sig_hash),
            "1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93"
        );
        assert_eq!(
            to_hex(&b46.dex_meta),
            "46f6851b55e7de70b098303f5085926f23dda3eec96598ec69fd9cb0ef745fe9"
        );
        assert_eq!(
            to_hex(&b46.so_meta),
            "d698b964b0f25be8ed4691ecdf9ece558674436c54485907b1b8551dc8eb9295"
        );
        assert_eq!(
            IntegrityBaseline::for_app_version("26.46.0", "arm64-v8a"),
            Some(b46)
        );
        let latest = IntegrityBaseline::default();
        assert_eq!(
            to_hex(&latest.sig_hash),
            "1684414033eb263e2c615f8b7df5ed8793850a07656304997fbf07e9e21e1e93"
        );
        assert_eq!(
            to_hex(&latest.dex_meta),
            "e6392a8ff72a65155aef6112cafeb22ed80b8c9025a24c3ee1298eb9e4beba1a"
        );
        assert_eq!(
            to_hex(&latest.so_meta),
            "3a437008080df6e0ea7ba7bdd606f515a1e5610c13cef1c3ee81688da0dfd7fc"
        );
        assert_eq!(
            IntegrityBaseline::for_app_version("26.46.1", "arm64-v8a"),
            Some(latest)
        );
        assert!(IntegrityBaseline::for_max_26_44_0("mips").is_none());
        assert!(IntegrityBaseline::for_max_26_44_1("mips").is_none());
        assert!(IntegrityBaseline::for_max_26_46_0("mips").is_none());
        assert!(IntegrityBaseline::for_max_26_46_1("mips").is_none());
    }
}
