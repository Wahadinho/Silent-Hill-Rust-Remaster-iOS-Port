// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The programs file: each drawing program's first compile stage, carried inside the app, so a Mac makes only the
//! second stage and a made mix of settings is read back at once (vendor/wgpu-hal-25.0.2/src/metal/programs.rs, where
//! the reading is; tools/pack-programs.sh makes the file from the build it ships with).

/// The programs file to use, named before the card is opened. A file that is not there, or that this Mac will not
/// load, changes nothing: every program is made as before.
pub fn carried(path: std::path::PathBuf) {
    wgpu::hal::metal::programs::set_file(path);
}

/// The programs file `path` known by its index (each program's key, made from its text, its place and its lengths:
/// FNV-1a over the count, the dictionary's length and the index, the same on every Mac and in every build): two files
/// alike here carry the same programs. None: no such file, or not a programs file.
pub fn identity(path: &std::path::Path) -> Option<u64> {
    use std::os::unix::fs::FileExt as _;
    let file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 16];
    file.read_exact_at(&mut head, 0).ok()?;
    if &head[..8] != b"SHPROGS2" {
        return None;
    }
    let count = u64::from(u32::from_le_bytes([head[8], head[9], head[10], head[11]]));
    let dictionary = u64::from(u32::from_le_bytes([head[12], head[13], head[14], head[15]]));
    let mut index = vec![0u8; usize::try_from(count * 40).ok()?];
    file.read_exact_at(&mut index, 16 + dictionary).ok()?;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in head[8..].iter().chain(&index) {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some(hash)
}

/// Stages loaded from the programs file; stages it does not hold; stages it holds that this Mac did not load, or
/// loaded and then made no pipeline of (those made from their text as before).
pub fn counts() -> [u64; 3] {
    wgpu::hal::metal::programs::counts()
}

/// Whether a programs file is read, each stage looked up in it first (one is in the app and is a whole programs file,
/// and SH_PROGRAMS does not turn it off): false with none, or with SH_PROGRAMS=off.
pub fn reading() -> bool {
    wgpu::hal::metal::programs::reading()
}

/// How many stages this thread made the old way so far though a programs file is read (the file does not hold them, or
/// this Mac did not take them).
pub fn old_way_here() -> u64 {
    wgpu::hal::metal::programs::old_way_here()
}

/// On this thread from now, nothing is compiled and no pipeline made (a stand-in answers, never drawn): for listing
/// every program's text (SH_PROGRAMS=dump:DIR).
pub fn dry_here(on: bool) {
    wgpu::hal::metal::programs::dry_here(on);
}

/// The programs file `out` made of every program in `folder` that has its facts (<key>.info, listed by the game with
/// SH_PROGRAMS=dump) and its first stage compiled (<key>.metallib, tools/pack-programs/compile.sh): each packed with
/// zstd against one dictionary made from the libraries themselves, in the form the reading takes. A key that stood for
/// two texts (<key>.clash) is left out and said: the game makes that program as before. The file is then read back
/// (check): a library not stamped macOS 14.0 leaves no file. What it made and the check, a line each.
pub fn pack(folder: &std::path::Path, out: &std::path::Path) -> Result<String, String> {
    use std::io::Write as _;
    let said = |e: std::io::Error| format!("{}: {e}", folder.display());
    let (mut keys, mut clashes, mut texts) = (Vec::new(), 0, 0);
    for entry in std::fs::read_dir(folder).map_err(said)? {
        let name = entry.map_err(said)?.file_name().to_string_lossy().into_owned();
        texts += usize::from(name.ends_with(".metal"));
        let Some(key) = name.strip_suffix(".info") else { continue };
        if folder.join(format!("{key}.clash")).exists() {
            clashes += 1;
        } else if folder.join(format!("{key}.metallib")).exists()
            && let Ok(number) = u128::from_str_radix(key, 16)
        {
            keys.push((number, key.to_string()));
        }
    }
    keys.sort();
    // A program unpacked: its facts, then its library.
    let read = |key: &str| -> Result<(Vec<u8>, u32), String> {
        let mut bytes = std::fs::read(folder.join(format!("{key}.info"))).map_err(said)?;
        let facts = bytes.len() as u32;
        bytes.extend(std::fs::read(folder.join(format!("{key}.metallib"))).map_err(said)?);
        Ok((bytes, facts))
    };
    // The dictionary: from some 3,000 of them spread over the whole (none where there are too few to make one).
    let samples: Vec<Vec<u8>> = keys.iter().step_by((keys.len() / 3000).max(1)).map(|(_, k)| read(k).map(|r| r.0)).collect::<Result<_, _>>()?;
    let dictionary = zstd::dict::from_samples(&samples, 1 << 20).unwrap_or_default();
    drop(samples);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(6));
    let chunk = keys.len().div_ceil(threads).max(1);
    let packed: Vec<Result<Vec<(Vec<u8>, u32, u32)>, String>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = keys
            .chunks(chunk)
            .map(|part| {
                let (dictionary, read) = (&dictionary, &read);
                scope.spawn(move || {
                    let mut pack = if dictionary.is_empty() { zstd::bulk::Compressor::new(if cfg!(target_os = "ios") { 3 } else { 19 }) } else { zstd::bulk::Compressor::with_dictionary(if cfg!(target_os = "ios") { 3 } else { 19 }, dictionary) }.map_err(|e| e.to_string())?;
                    part.iter()
                        .map(|(_, key)| {
                            let (bytes, facts) = read(key)?;
                            Ok((pack.compress(&bytes).map_err(|e| e.to_string())?, facts, bytes.len() as u32))
                        })
                        .collect()
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("a packing thread stopped".into()))).collect()
    });
    let mut all = Vec::with_capacity(keys.len());
    for part in packed {
        all.extend(part?);
    }
    let mut at = 16 + dictionary.len() as u64 + 40 * keys.len() as u64;
    let (mut lines, mut unpacked) = (Vec::with_capacity(40 * keys.len()), 0u64);
    for ((key, _), (bytes, facts, whole)) in keys.iter().zip(&all) {
        lines.extend(key.to_le_bytes());
        lines.extend(at.to_le_bytes());
        for n in [bytes.len() as u32, *facts, *whole, 0] {
            lines.extend(n.to_le_bytes());
        }
        at += bytes.len() as u64;
        unpacked += u64::from(*whole);
    }
    let said = |e: std::io::Error| format!("{}: {e}", out.display());
    let part = out.with_extension("part");
    let mut file = std::io::BufWriter::new(std::fs::File::create(&part).map_err(said)?);
    file.write_all(b"SHPROGS2").map_err(said)?;
    file.write_all(&(keys.len() as u32).to_le_bytes()).map_err(said)?;
    file.write_all(&(dictionary.len() as u32).to_le_bytes()).map_err(said)?;
    file.write_all(&dictionary).map_err(said)?;
    file.write_all(&lines).map_err(said)?;
    for (bytes, _, _) in &all {
        file.write_all(bytes).map_err(said)?;
    }
    file.into_inner().map_err(|e| e.to_string())?.sync_all().map_err(said)?;
    std::fs::rename(&part, out).map_err(said)?;
    let checked = check(out).inspect_err(|_| drop(std::fs::remove_file(out)))?;
    Ok(format!(
        "{}: {} programs of {texts} texts listed, {at} bytes ({unpacked} unpacked, the dictionary {}); left out for a key clash: {clashes}\n{checked}",
        out.display(),
        keys.len(),
        dictionary.len()
    ))
}

/// Bytes 11 to 15 of a library's header: the oldest macOS that loads it (0x81, the Mac, then the version: 14, 0, 0).
/// Xcode's metal stamps it from -mmacosx-version-min (compile.sh gives 14.0); left to itself it stamps a macOS of its own
/// (26.0 for Xcode 27), and every Mac on an older macOS refuses each library so stamped. Measured on this Mac: 14.0 gives
/// 81 0e 00 00 00, 15.0 gives 81 0f 00 00 00, 26.0 gives 81 1a 00 00 00.
const MACOS_14: [u8; 5] = [0x81, 0x0e, 0x00, 0x00, 0x00];

/// Every library in the programs file `file` unpacked and its stamp read: a line saying each is stamped macOS 14.0, or
/// what is not.
pub fn check(file: &std::path::Path) -> Result<String, String> {
    let short = || format!("{}: not a whole programs file", file.display());
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let word = |at: usize| bytes.get(at..at + 4).map(|w| u32::from_le_bytes(w.try_into().unwrap_or_default()) as usize);
    if bytes.get(..8) != Some(&b"SHPROGS2"[..]) {
        return Err(short());
    }
    let (n, dictionary) = (word(8).ok_or_else(short)?, word(12).ok_or_else(short)?);
    let index = bytes.get(16 + dictionary..16 + dictionary + 40 * n).ok_or_else(short)?;
    let unpacker = if dictionary == 0 { zstd::bulk::Decompressor::new() } else { zstd::bulk::Decompressor::with_dictionary(&bytes[16..16 + dictionary]) };
    let mut unpacker = unpacker.map_err(|e| e.to_string())?;
    let (mut wrong, mut first) = (0, None);
    for line in index.chunks_exact(40) {
        let key = u128::from_le_bytes(line[..16].try_into().unwrap_or_default());
        let at = u64::from_le_bytes(line[16..24].try_into().unwrap_or_default()) as usize;
        let [packed, facts, whole] = [24, 28, 32].map(|o| u32::from_le_bytes(line[o..o + 4].try_into().unwrap_or_default()) as usize);
        let program = unpacker.decompress(bytes.get(at..at + packed).ok_or_else(short)?, whole).map_err(|e| format!("{key:032x}: {e}"))?;
        let stamp = program.get(facts..).filter(|library| library.starts_with(b"MTLB")).and_then(|library| library.get(11..16));
        if stamp != Some(&MACOS_14[..]) {
            wrong += 1;
            first.get_or_insert((key, stamp.map(<[u8]>::to_vec)));
        }
    }
    match first {
        None => Ok(format!("{}: every one of its {n} libraries stamped macOS 14.0", file.display())),
        Some((key, stamp)) => Err(format!(
            "{}: {wrong} of its {n} libraries not stamped macOS 14.0 (the first {key:032x}, stamped {stamp:02x?}): compile them with -mmacosx-version-min=14.0 (tools/pack-programs/compile.sh)",
            file.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    /// A folder of two listed programs whose libraries carry the stamp `stamp`, packed: the packing's answer and whether
    /// the file is there.
    fn packed(name: &str, stamp: [u8; 5]) -> (Result<String, String>, bool) {
        let folder = std::env::temp_dir().join(format!("programs-stamp-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        std::fs::create_dir_all(&folder).unwrap();
        for key in ["0000000000000000000000000000000a", "0000000000000000000000000000000b"] {
            std::fs::write(folder.join(format!("{key}.info")), format!("name fs_{key}\n")).unwrap();
            let mut library = b"MTLB\x01\x80\x02\x00\x07\x00\x00".to_vec();
            library.extend(stamp);
            library.extend([0u8; 64]);
            std::fs::write(folder.join(format!("{key}.metallib")), library).unwrap();
        }
        let out = folder.join("programs.pack");
        let said = super::pack(&folder, &out);
        let there = out.exists();
        drop(std::fs::remove_dir_all(&folder));
        (said, there)
    }

    #[test]
    fn a_library_not_stamped_macos_14_leaves_no_file() {
        let (said, there) = packed("14", super::MACOS_14);
        assert!(there && said.as_ref().is_ok_and(|s| s.ends_with("every one of its 2 libraries stamped macOS 14.0")), "{said:?}");
        let (said, there) = packed("26", [0x81, 0x1a, 0x00, 0x00, 0x00]);
        assert!(!there && said.as_ref().is_err_and(|s| s.contains("2 of its 2 libraries not stamped macOS 14.0")), "{said:?}");
    }
}
