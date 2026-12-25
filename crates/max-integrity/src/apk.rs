use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::{IntegrityBaseline, IntegrityError, DEX_META_SIZE_LIMIT, SO_META_SIZE_LIMIT};

const EOCD_SIGNATURE: [u8; 4] = *b"PK\x05\x06";
const APK_SIG_BLOCK_MAGIC: [u8; 16] = *b"APK Sig Block 42";
const APK_SIG_SCHEME_V2_ID: u32 = 0x7109_871a;
const APK_SIG_SCHEME_V3_ID: u32 = 0xf053_68c0;
const MAX_EOCD_SEARCH_WINDOW: u64 = 22 + 65_535;

/// Compute a full `IntegrityBaseline` directly from a base APK and optional split APKs.
pub fn baseline_from_apks(
    base_apk: &Path,
    split_apks: &[PathBuf],
    abi: &str,
) -> Result<IntegrityBaseline, IntegrityError> {
    let sig_hash = compute_sig_hash(base_apk)?;
    let dex_meta = calculate_meta(base_apk, &[], ".dex", DEX_META_SIZE_LIMIT, false, abi)?;
    let so_meta = calculate_meta(base_apk, split_apks, ".so", SO_META_SIZE_LIMIT, true, abi)?;
    Ok(IntegrityBaseline {
        sig_hash,
        dex_meta,
        so_meta,
    })
}

/// Extract X.509 DER signing certificates from an APK's Signing Block (v3 preferred, else v2)
/// and compute `SHA256(cert_0_der || ... || cert_k_der)`, matching `libmax.so` (`0x84470`).
pub fn compute_sig_hash(apk_path: &Path) -> Result<[u8; 32], IntegrityError> {
    let mut file = File::open(apk_path)?;
    let certs = extract_apk_signing_certs(&mut file)?;
    let mut hasher = Sha256::new();
    for cert in &certs {
        hasher.update(cert);
    }
    Ok(hasher.finalize().into())
}

/// Parse the APK Signing Block located immediately before the ZIP Central Directory
/// and extract the signer X.509 DER certificates (preferring v3 over v2).
pub fn extract_apk_signing_certs<R: Read + Seek>(
    reader: &mut R,
) -> Result<Vec<Vec<u8>>, IntegrityError> {
    let file_len = reader.seek(SeekFrom::End(0))?;
    if file_len < 22 {
        return Err(IntegrityError::InvalidApk("file smaller than ZIP EOCD"));
    }

    let search_len = file_len.min(MAX_EOCD_SEARCH_WINDOW) as usize;
    reader.seek(SeekFrom::End(-(search_len as i64)))?;
    let mut tail = vec![0u8; search_len];
    reader.read_exact(&mut tail)?;

    let eocd_rel = find_eocd(&tail).ok_or(IntegrityError::InvalidApk("ZIP EOCD not found"))?;
    let cd_offset = u32::from_le_bytes(
        tail[eocd_rel + 16..eocd_rel + 20]
            .try_into()
            .map_err(|_| IntegrityError::InvalidApk("truncated EOCD"))?,
    ) as u64;

    if cd_offset < 24 || cd_offset > file_len {
        return Err(IntegrityError::InvalidApk(
            "invalid Central Directory offset",
        ));
    }

    // Read trailing size_of_block (u64) + 16-byte magic right before Central Directory.
    reader.seek(SeekFrom::Start(cd_offset - 24))?;
    let mut footer = [0u8; 24];
    reader.read_exact(&mut footer)?;
    if footer[8..24] != APK_SIG_BLOCK_MAGIC {
        return Err(IntegrityError::MissingSignature);
    }
    let block_size_bottom = u64::from_le_bytes(footer[0..8].try_into().unwrap());
    if block_size_bottom < 24 {
        return Err(IntegrityError::InvalidApk("APK Signing Block too small"));
    }

    let block_start = cd_offset
        .checked_sub(block_size_bottom)
        .and_then(|v| v.checked_sub(8))
        .ok_or(IntegrityError::InvalidApk("APK Signing Block underflow"))?;

    reader.seek(SeekFrom::Start(block_start))?;
    let mut top_size_buf = [0u8; 8];
    reader.read_exact(&mut top_size_buf)?;
    let block_size_top = u64::from_le_bytes(top_size_buf);
    if block_size_top != block_size_bottom {
        return Err(IntegrityError::InvalidApk(
            "APK Signing Block top/bottom size mismatch",
        ));
    }

    let pairs_len = usize::try_from(block_size_bottom - 24)
        .map_err(|_| IntegrityError::InvalidApk("APK Signing Block too large"))?;
    let mut pairs = vec![0u8; pairs_len];
    reader.read_exact(&mut pairs)?;

    let mut v2_block: Option<&[u8]> = None;
    let mut v3_block: Option<&[u8]> = None;

    let mut pos = 0usize;
    while pos < pairs.len() {
        let pair_len = read_u64_le(&pairs, &mut pos)? as usize;
        if pair_len < 4 || pos.saturating_add(pair_len) > pairs.len() {
            return Err(IntegrityError::InvalidApk("malformed Signing Block pair"));
        }
        let id = u32::from_le_bytes(pairs[pos..pos + 4].try_into().unwrap());
        let value = &pairs[pos + 4..pos + pair_len];
        pos += pair_len;

        match id {
            APK_SIG_SCHEME_V2_ID => v2_block = Some(value),
            APK_SIG_SCHEME_V3_ID => v3_block = Some(value),
            _ => {}
        }
    }

    let chosen = v3_block
        .or(v2_block)
        .ok_or(IntegrityError::MissingSignature)?;
    parse_scheme_v2_v3_certs(chosen)
}

fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < 22 {
        return None;
    }
    let mut i = tail.len() - 22;
    loop {
        if tail[i..i + 4] == EOCD_SIGNATURE {
            let comment_len = u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize;
            if i + 22 + comment_len == tail.len() {
                return Some(i);
            }
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

/// Parses the length-prefixed `signers` sequence shared by APK Signature Scheme v2 and v3:
/// `signers -> signer -> signed_data -> (digests, certificates, ...)`.
fn parse_scheme_v2_v3_certs(scheme_block: &[u8]) -> Result<Vec<Vec<u8>>, IntegrityError> {
    let mut pos = 0usize;
    let signers_slice = read_len_prefixed_u32(scheme_block, &mut pos)?;
    let mut certs = Vec::new();

    let mut sp = 0usize;
    while sp < signers_slice.len() {
        let signer = read_len_prefixed_u32(signers_slice, &mut sp)?;
        let mut s_pos = 0usize;
        let signed_data = read_len_prefixed_u32(signer, &mut s_pos)?;

        let mut sd_pos = 0usize;
        let _digests = read_len_prefixed_u32(signed_data, &mut sd_pos)?;
        let certs_seq = read_len_prefixed_u32(signed_data, &mut sd_pos)?;

        let mut cp = 0usize;
        while cp < certs_seq.len() {
            let cert = read_len_prefixed_u32(certs_seq, &mut cp)?;
            certs.push(cert.to_vec());
        }
    }

    if certs.is_empty() {
        return Err(IntegrityError::MissingSignature);
    }
    Ok(certs)
}

fn read_u64_le(buf: &[u8], pos: &mut usize) -> Result<u64, IntegrityError> {
    if pos.saturating_add(8) > buf.len() {
        return Err(IntegrityError::InvalidApk("unexpected EOF reading u64"));
    }
    let v = u64::from_le_bytes(buf[*pos..*pos + 8].try_into().unwrap());
    *pos += 8;
    Ok(v)
}

fn read_len_prefixed_u32<'a>(buf: &'a [u8], pos: &mut usize) -> Result<&'a [u8], IntegrityError> {
    if pos.saturating_add(4) > buf.len() {
        return Err(IntegrityError::InvalidApk("unexpected EOF reading u32 len"));
    }
    let len = u32::from_le_bytes(buf[*pos..*pos + 4].try_into().unwrap()) as usize;
    *pos += 4;
    if pos.saturating_add(len) > buf.len() {
        return Err(IntegrityError::InvalidApk(
            "length-prefixed slice exceeds bounds",
        ));
    }
    let slice = &buf[*pos..*pos + len];
    *pos += len;
    Ok(slice)
}

/// Faithful Rust port of `CallsSdkInitializer.calculateMeta(context, ext, sizeLimit, filterByArch)`.
pub fn calculate_meta(
    base_apk: &Path,
    split_apks: &[PathBuf],
    ext: &str,
    size_limit: i32,
    filter_by_arch: bool,
    abi: &str,
) -> Result<[u8; 32], IntegrityError> {
    let mut hasher = Sha256::new();
    calculate_for_zip(base_apk, ext, size_limit, filter_by_arch, abi, &mut hasher)?;
    if filter_by_arch {
        for split in split_apks {
            calculate_for_zip(split, ext, size_limit, filter_by_arch, abi, &mut hasher)?;
        }
    }
    Ok(hasher.finalize().into())
}

fn calculate_for_zip(
    zip_path: &Path,
    ext: &str,
    size_limit: i32,
    filter_by_arch: bool,
    abi: &str,
    hasher: &mut Sha256,
) -> Result<(), IntegrityError> {
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;

    let arch_prefix = if filter_by_arch {
        Some(format!("lib/{abi}/"))
    } else {
        None
    };

    let mut matching: Vec<(String, usize)> = Vec::new();
    for idx in 0..archive.len() {
        let entry = archive.by_index_raw(idx)?;
        let name = entry.name();
        if let Some(prefix) = &arch_prefix {
            if !name.starts_with(prefix.as_str()) {
                continue;
            }
        }
        if !name.ends_with(ext) {
            continue;
        }
        matching.push((name.to_owned(), idx));
    }

    // Matches `xs4.o1(arrayList2, new s6((byte) 2))` -> `ej0.i(a.getName(), b.getName())`.
    matching.sort_by(|a, b| a.0.cmp(&b.0));

    let mut buf = Vec::new();
    for (_, idx) in matching {
        let mut entry = archive.by_index(idx)?;
        let entry_size = entry.size() as usize;
        let to_read = if size_limit < 0 {
            entry_size
        } else {
            entry_size.min(size_limit as usize)
        };
        buf.resize(to_read, 0);
        entry.read_exact(&mut buf)?;
        hasher.update(&buf);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_apk_live_hashes_match_builtin_constants_if_present() {
        let cases = [
            (
                "MAX_APK_26_44_0",
                IntegrityBaseline::for_max_26_44_0 as fn(&str) -> Option<IntegrityBaseline>,
            ),
            (
                "MAX_APK_26_44_1",
                IntegrityBaseline::for_max_26_44_1 as fn(&str) -> Option<IntegrityBaseline>,
            ),
            (
                "MAX_APK_26_45_0",
                IntegrityBaseline::for_max_26_45_0 as fn(&str) -> Option<IntegrityBaseline>,
            ),
            (
                "MAX_APK_26_46_0",
                IntegrityBaseline::for_max_26_46_0 as fn(&str) -> Option<IntegrityBaseline>,
            ),
            (
                "MAX_APK_26_46_1",
                IntegrityBaseline::for_max_26_46_1 as fn(&str) -> Option<IntegrityBaseline>,
            ),
        ];

        for (env_var, lookup) in cases {
            let Some(apk_path) = std::env::var_os(env_var).map(std::path::PathBuf::from) else {
                continue;
            };
            if !apk_path.exists() {
                continue;
            }
            for abi in ["arm64-v8a", "armeabi-v7a", "x86_64", "x86"] {
                let computed = IntegrityBaseline::from_apk(&apk_path, abi)
                    .expect("failed to compute baseline from APK");
                let builtin = lookup(abi).unwrap();
                assert_eq!(
                    computed,
                    builtin,
                    "mismatch for {} ABI {abi}",
                    apk_path.display()
                );
            }
        }
    }
}
