// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The 3D scene's pictures, converted once into full colour (`engine::assets::Picture`, the record `pictures3d/<name>`),
//! each named: one picture per picture file and palette, one layer per colour row the game can draw it with (which row
//! is the game's choice, kept as a part's layer), its colours final, Clear, SeeThrough and Solid texels made here by
//! part 1's rule (`pictures`): the 5-bit colours widened exactly (c << 3 | c >> 2), alpha 0 Clear, 128 SeeThrough (the
//! file's see-through bit), 255 Solid. No colour table and no place of one is written anywhere. The index
//! (`pictures3d/index`, `game::records::pictures3d::Pictures3d`) lists every picture with the material it is the
//! picture of, its rows and its palettes. Every picture is written under the one name the game asks for it by
//! (`game::records::pictures3d::in_palette`): never a name per colour row.
//!
//! - The characters' pictures: each character kind's own TIM file (its kind's texture file in the game's character
//!   table), one picture per palette, named by the character (Harry, Cheryl and the grey children by the game's names
//!   for them, every other by its file's name in small letters) and `.p<palette>` past palette 0, one layer per colour
//!   row of that palette; its material is the file's name. A palette is 16 of the file's colour rows: the game's
//!   palette `p` with a primitive's colour row `r` is the file's colour row r + 16p (a fact of the file, read only
//!   here).
//! - The models' materials: every material of every model library and every chunk's own library that is not a
//!   character's is the TIM file of the same name, the first of that name in the file table (the game's search from
//!   file 0), one layer per colour row of the file, named by the material, texels from the file's top-left corner. The
//!   items' library BG/BG_ITEM.PLM by the same rule, from the place the game gives each of its two materials by name
//!   (BODYPROG's): TIM00 ITEM/TIM00.TIM from its corner; BG_ETC TIM/BG_ETC.TIM from 192 texel rows down, named
//!   `BG_ETC_at_0_192` (`at_corner`), the file whole staying the effects' picture `BG_ETC`. A material no TIM file is
//!   named for gets no picture (listed in `Missing`).
//! - The item models' pictures (items.rs): every picture file an item model file draws from (the common items', the
//!   second, each item set's, the dial lock's), named by its file (`TIM02`, `FOOK`), one layer per colour row of
//!   the file, its material its name; one a material already named (TIM00) is that material's picture.
//! - The effects: the flies and the bugs are BG_ETC's picture with its colour rows 0 and 1, the lamps' glow the same
//!   picture with its colour row 2 (decision GLOWS), the boiler switch's light with its row 6; the snowflake's eight are
//!   BG_ETC's picture with the colours the file keeps in the first 16 words of its pixel rows 96 to 103 (the near
//!   one row 96, band `n` row 96 + n, the far one row 103), where the game draws it from; the rain's seven the same
//!   picture with the colours of its pixel rows 104 to 111 (the far one row 104, band `n` row 104 + n); the flame is
//!   FLAME's picture with its one row; the glass is GLASS's picture with its one row. Each one layer.
//! - The blood: TIM/BLD.TIM's picture with each colour row the game's blood colour rule can pick (its palette
//!   numbers 0, 4, 5, 6, 7 and 9 are the file's colour rows of those numbers), named blood_<number> (decision BLOOD);
//!   and the blood's shape, the same picture through its colour row 2 (the colours the game draws every fogged blood
//!   draw with: one grey, see-through, and Clear), named blood_shape (decision BLOODDRAW (1)); the same picture through
//!   its colour row 1 is Split Head's slime (`slime`), through its row 3 gunfire's flash (`gunfire`), through its row 10
//!   the patch of water in the sewer's exit key's shimmer (`shimmer_water`). Each one layer.
//! - Split Head's strands: TIM/EF.TIM's picture with its colour row. The Twinfeeler's ground patches: BG/SPUM602F.TIM through what
//!   the game makes of its colour row 1 when the place starts (`dirt_add`: each colour past the eighth, less the eighth; `dirt_subtract`:
//!   each before it, the eighth less it), TEST/WARMTEST.TIM through the rubble's ramp (`dirt_rubble`).
//! - The room of screens' pictures (map4_s03): TIM/TV1.TIM, TV2.TIM and TV3.TIM, each whole, a layer per colour row
//!   (`screens_1` to `screens_3`).
//! - The map's own effects: the water's picture (TIM/WATER.TIM) with its two colour rows, the drops' and the sheets'; the
//!   fire's (TIM/FIRE.TIM) with its two, the flames' and the smoke's; the shine's (TIM/ENBAN.TIM). Each one layer. The
//!   drains' wave (TIM/DR_WAVE.TIM): its colour row 1 the reflection's picture; its colour row 0 baked into the picture
//!   the chunks' water draws (`DWAVE`): 128 layers, one for each step of the two scrolling layers the game draws into
//!   it (they come round after 128 steps), each the 32 x 32 picture at rows 224 to 255 where the chunks' places read it.
//! - The lake side's: the cracking ground's picture (TIM/GROUND.TIM), a layer per colour row; the lighthouse beam's
//!   (TIM/LHEFFECT.TIM): its picture and seven more, each the one before blurred by the game's rule for it (`blurred`),
//!   a layer each, all through the file's one colour row.

use std::collections::BTreeSet;
use std::path::Path;

use engine::assets::Picture as Layers;
use engine::named::write_record;
use game::records::pictures3d::{
    ACID_ADD, ACID_SUBTRACT, BEAM, BEAM_LAYERS, BLOOD, BLOOD_PALETTES, BLOOD_SHAPE, BOSS_BOLTS, BOSS_FLASHES, BOSS_PIECES, BUGS, CHERYL, DIRT_ADD, DIRT_RUBBLE, DIRT_SUBTRACT, ENDING_SPRITES, ENDING_STREAKS, Entry, FIRE_FLAKES, FIRE_SMOKE, FLAME, FLIES, GLASS, GLOW, GREY_CHILD, GROUND_CRACKS, GUNFIRE, HARRY, in_palette, INDEX, Pictures3d, RAIN_BAND_1, RAIN_BANDS, RAIN_FAR, SCREENS, SHIMMER_WATER, SHINE, SLIME, SNOW_BANDS, SNOW_FAR, SNOW_NEAR, STRANDS, SWITCH_GLOW, WATER_DROPS, WATER_SHEET, WAVE, WAVE_LAYERS, WAVE_REFLECTION,
};

use crate::Disc;
use crate::files::Files;
use crate::pictures::{self, Picture};

/// The characters the game names its pictures for, by their texture files (the character table's texture file of
/// Harry, kind 1; Cheryl, kind 28; the grey children, kind 8); every other character's picture is named by its file.
const CHARACTERS: [(&str, &str); 3] = [(HARRY, "CHARA/HERO.TIM"), (CHERYL, "CHARA/SRL.TIM"), (GREY_CHILD, "CHARA/CLD3.TIM")];

/// The colour rows one palette of a character's file takes: palette `p`'s row `r` is the file's row r + 16p.
const PALETTE_ROWS: usize = 16;

/// The effects' pictures.
const EFFECTS: &str = "TIM/BG_ETC.TIM";
const FLAME_FILE: &str = "TIM/FLAME.TIM";
/// The breaking glass's picture (one colour row).
const GLASS_FILE: &str = "TIM/GLASS.TIM";
/// The last fight's bolts, its bursts' pieces and its flash (their colours by row).
const BOSS_BOLTS_FILE: &str = "TIM/BOSEF00.TIM";
const BOSS_PIECES_FILE: &str = "TIM/EF1.TIM";
const BOSS_FLASH_FILE: &str = "TIM/ELAST3.TIM";
/// The endings' effect's two pictures (each drawn through its first colour row).
const ENDING_FILES: [(&str, &str); 2] = [("TIM/ELAST.TIM", ENDING_SPRITES), ("TIM/ELAST2.TIM", ENDING_STREAKS)];
/// The map's own effects' pictures.
const WATER_FILE: &str = "TIM/WATER.TIM";
const FIRE_FILE: &str = "TIM/FIRE.TIM";
const SHINE_FILE: &str = "TIM/ENBAN.TIM";
const WAVE_FILE: &str = "TIM/DR_WAVE.TIM";
/// The 32 x 32 picture the chunks' water draws, as the game draws it each step: where its rows lie in the chunks' places.
const WAVE_SIZE: usize = 32;
const WAVE_FIRST_ROW: usize = 224;
/// BG_ETC's colour rows the flies, the bugs and the lamps' glow are drawn with.
const FLIES_ROW: usize = 0;
const BUGS_ROW: usize = 1;
const GLOW_ROW: usize = 2;
/// The colour row the boiler switch's light in map1_s00 is drawn with.
const SWITCH_GLOW_ROW: usize = 6;
/// BG_ETC's pixel rows whose first 16 words are the snowflake's colours: the near one's, band `n`'s (96 + n) and the
/// far one's.
const SNOW_NEAR_ROW: usize = 96;
const SNOW_FAR_ROW: usize = 103;
/// BG_ETC's pixel rows whose first 16 words are the rain's colours: the far one's (outside halved depth 64-255) and
/// band `n`'s (104 + n; band 1 the weapons' beams' alone).
const RAIN_FAR_ROW: usize = 104;
/// The blood's picture (file 1802); the game's palette number `p` for it is the file's colour row `p`.
const BLOOD_FILE: &str = "TIM/BLD.TIM";
/// The acid's picture, two colour rows.
const ACID_FILE: &str = "TIM/BLOOD.TIM";
/// The blood file's colour row the game draws every fogged blood draw with: the blood's shape.
const BLOOD_SHAPE_ROW: usize = 2;
/// The blood file's colour rows of Split Head's slime and gunfire's flash.
const SLIME_ROW: usize = 1;
const GUNFIRE_ROW: usize = 3;
/// The blood file's colour row of the patch of water in the sewer's exit key's shimmer.
const SHIMMER_WATER_ROW: usize = 10;
/// Split Head's strands' picture, one colour row.
const STRANDS_FILE: &str = "TIM/EF.TIM";
/// The Twinfeeler's ground's picture and the colour row the game works from.
const DIRT_FILE: &str = "BG/SPUM602F.TIM";
const DIRT_ROW: usize = 1;
/// The rubble's picture (4-bit pixels and its own colours, of which the game keeps only the pixels).
const RUBBLE_FILE: &str = "TEST/WARMTEST.TIM";

/// The room of screens' pictures (map4_s03), in the order the game reads them.
const SCREEN_FILES: [&str; 3] = ["TIM/TV1.TIM", "TIM/TV2.TIM", "TIM/TV3.TIM"];

/// The cracking ground's picture and the lighthouse beam's.
const GROUND_FILE: &str = "TIM/GROUND.TIM";
const BEAM_FILE: &str = "TIM/LHEFFECT.TIM";

/// A 4-bit picture (`width` words a row) blurred once as the game blurs the beam's light picture (Version 1's
/// maps/map6_s02.rs blur_picture): each texel's colour number the mean of the 8 around it, rounded up, those off the
/// edge 0.
fn blurred(width: usize, words: &[u16]) -> Vec<u16> {
    let (wide, high) = ((width * 4) as isize, (words.len() / width) as isize);
    let at = |x: isize, y: isize| -> u32 {
        if x < 0 || y < 0 || x >= wide || y >= high {
            return 0;
        }
        u32::from(words[y as usize * width + x as usize / 4] >> (x as usize % 4 * 4) & 0xF)
    };
    let mut out = vec![0u16; words.len()];
    for y in 0..high {
        for x in 0..wide {
            let around = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
            let sum: u32 = around.iter().map(|&(dx, dy)| at(x + dx, y + dy)).sum();
            out[y as usize * width + x as usize / 4] |= (((sum + 7) >> 3) as u16) << (x as usize % 4 * 4);
        }
    }
    out
}

/// A 16-bit colour made final (part 1's rule): 0 Clear, the see-through bit SeeThrough, any other Solid.
fn colour(word: u16) -> [u8; 4] {
    if word == 0 {
        return [0, 0, 0, pictures::CLEAR];
    }
    let c = |shift: u16| {
        let c = (word >> shift & 31) as u8;
        c << 3 | c >> 2
    };
    [c(0), c(5), c(10), if word & 0x8000 != 0 { pictures::SEE_THROUGH } else { pictures::SOLID }]
}

/// BG_ETC's 4-bit picture (`width` words a row) through the 16 colours its pixel row `row` begins with.
fn through_row(width: usize, words: &[u16], row: usize) -> Result<Picture, String> {
    let colours = words.get(row * width..row * width + 16).ok_or_else(|| format!("{EFFECTS}: no pixel row {row} of 16 words"))?;
    let height = words.len() / width;
    let mut texels = Vec::with_capacity(width * 4 * height * 4);
    for y in 0..height {
        for x in 0..width * 4 {
            let index = words[y * width + x / 4] >> (x % 4 * 4) & 0xF;
            texels.extend_from_slice(&colour(colours[index as usize]));
        }
    }
    Ok(Picture { width: (width * 4) as u32, height: height as u32, texels })
}

/// A 4-bit picture (`width` words a row) through 16 given colours.
fn through_colours(width: usize, words: &[u16], colours: &[u16; 16]) -> Picture {
    let height = words.len() / width;
    let mut texels = Vec::with_capacity(width * 4 * height * 4);
    for y in 0..height {
        for x in 0..width * 4 {
            let index = words[y * width + x / 4] >> (x % 4 * 4) & 0xF;
            texels.extend_from_slice(&colour(colours[index as usize]));
        }
    }
    Picture { width: (width * 4) as u32, height: height as u32, texels }
}

/// What the game makes of the ground's colour row: from the eighth colour, what each lighter one adds and what each darker one takes away
/// (the game's scale of these is 1, its offset of the eighth 0: its numbers). Each see-through; the black stays Clear.
fn dirt_colours(row: &[u16]) -> ([u16; 16], [u16; 16]) {
    let channels = |c: u16| [(c & 31) as i32, (c >> 5 & 31) as i32, (c >> 10 & 31) as i32];
    let word = |c: [i32; 3]| (c[0].clamp(0, 31) | c[1].clamp(0, 31) << 5 | c[2].clamp(0, 31) << 10 | 0x8000) as u16;
    let key = channels(row[7]);
    let (mut adding, mut subtracting) = ([0u16; 16], [0u16; 16]);
    for i in 0..16 {
        let (c, ch) = (row[i], channels(row[i]));
        if c == 0 {
            continue;
        }
        if i < 7 {
            subtracting[i] = word([key[0] - ch[0], key[1] - ch[1], key[2] - ch[2]]);
        } else {
            adding[i] = word([ch[0] - key[0], ch[1] - key[1], ch[2] - key[2]]);
        }
    }
    (adding, subtracting)
}

/// The rubble's ramp: clear, then 15 steps to dark grey (a little redder).
fn rubble_colours() -> [u16; 16] {
    std::array::from_fn(|i| {
        if i == 0 {
            return 0;
        }
        let v = |q12: i32| (((i as i32 * 2).wrapping_mul(q12)) >> 12).clamp(0, 31);
        let (red, rest) = (v(1638), v(1433));
        (red | rest << 5 | rest << 10 | 0x8000) as u16
    })
}

/// One picture of `rows`, a layer each (all one size).
pub(crate) fn layers(rows: &[Picture]) -> Result<Layers, String> {
    let first = rows.first().ok_or("a picture of no colour row")?;
    if rows.iter().any(|r| (r.width, r.height) != (first.width, first.height)) {
        return Err("colour rows of different sizes".into());
    }
    let texels = rows.iter().flat_map(|r| r.texels.iter().copied()).collect();
    Ok(Layers { width: first.width, height: first.height, layers: rows.len() as u32, texels })
}

/// Writes `rows` (from the file at `path`) as the picture `name`, a layer each.
fn write(d: &Disc, data: &Path, path: &str, name: &str, rows: &[Picture]) -> Result<(), String> {
    d.source(format!("pictures3d/{name}"), path);
    write_record(data, name, &mut layers(rows)?).map_err(|e| format!("pictures3d/{name}: {e}"))
}

/// Writes the picture `name` (a layer per colour row of `rows`), and lists it.
fn write_rows(d: &Disc, data: &Path, path: &str, index: &mut Pictures3d, name: &str, material: &str, rows: &[Picture]) -> Result<(), String> {
    write(d, data, path, name, rows)?;
    index.pictures.push(Entry { name: name.into(), material: material.into(), rows: rows.len() as u32, palettes: 1 });
    Ok(())
}

/// A pixel of the drains' wave's area: a 5-bit value a channel, and the mark of the texel last written there (the
/// game's pixel keeps its texel's see-through bit, and the water is drawn by it); `None` where the game wrote nothing
/// there yet.
type WavePixel = Option<([u8; 3], u8)>;

/// The wave picture's pixel `(x, y)` of colour row `source`, its texels `[r, g, b, a]`.
fn wave_texel(source: &Picture, x: usize, y: usize) -> [u8; 4] {
    let at = (y * source.width as usize + x) * 4;
    [source.texels[at], source.texels[at + 1], source.texels[at + 2], source.texels[at + 3]]
}

/// The layers of the chunks' water, for steps 0 to 127 of the game's two scrolling layers: each step the game draws, into
/// 32 x 32 pixels, the wave picture from `(0, t)` (t = step / 2, modulo 32) and over it the wave picture from `(s, 8)`
/// (s = (step + 1) / 4, modulo 32) whose see-through texels add (the first layer's other texels replace what is there;
/// a Clear texel writes nothing). A pixel is see-through or solid as the texel last written there (every colour of the
/// file's row is see-through, so the whole picture is: the water takes it away from what lies behind). A pixel never
/// written is Clear. Run over two rounds so what stays from a step before is what the game leaves.
fn wave_layers(source: &Picture) -> Vec<Picture> {
    let layers = WAVE_LAYERS as usize;
    let mut area: Vec<WavePixel> = vec![None; WAVE_SIZE * WAVE_SIZE];
    let mut baked = vec![Vec::new(); layers];
    for step in 1..=(2 * layers) {
        let t = (step >> 1) & 0x1F;
        let s = ((step + 1) >> 2) & 0x1F;
        for y in 0..WAVE_SIZE {
            for x in 0..WAVE_SIZE {
                let pixel = &mut area[y * WAVE_SIZE + x];
                let under = wave_texel(source, x, y + t);
                if under[3] != pictures::CLEAR {
                    *pixel = Some(([under[0] >> 3, under[1] >> 3, under[2] >> 3], under[3]));
                }
                let over = wave_texel(source, s + x, 8 + y);
                match over[3] {
                    pictures::CLEAR => {}
                    pictures::SEE_THROUGH => {
                        let [r, g, b] = pixel.map_or([0; 3], |(c, _)| c);
                        *pixel = Some(([(r + (over[0] >> 3)).min(31), (g + (over[1] >> 3)).min(31), (b + (over[2] >> 3)).min(31)], over[3]));
                    }
                    _ => *pixel = Some(([over[0] >> 3, over[1] >> 3, over[2] >> 3], over[3])),
                }
            }
        }
        if step > layers {
            let mut texels = vec![0u8; WAVE_SIZE * (WAVE_FIRST_ROW + WAVE_SIZE) * 4];
            for (i, p) in area.iter().enumerate() {
                if let Some((c, mark)) = p {
                    let at = (WAVE_FIRST_ROW * WAVE_SIZE + i) * 4;
                    texels[at..at + 4].copy_from_slice(&[c[0] << 3 | c[0] >> 2, c[1] << 3 | c[1] >> 2, c[2] << 3 | c[2] >> 2, *mark]);
                }
            }
            baked[step % layers] = texels;
        }
    }
    baked.into_iter().map(|texels| Picture { width: WAVE_SIZE as u32, height: (WAVE_FIRST_ROW + WAVE_SIZE) as u32, texels }).collect()
}

/// A character's file's pictures (one per colour row of the file) by palette: palette `p`'s row `r` is the file's
/// row r + 16p; a file of up to 16 rows is one palette of its rows.
fn by_palette(mut rows: Vec<Picture>) -> Result<Vec<Vec<Picture>>, String> {
    if rows.len() <= PALETTE_ROWS {
        return Ok(vec![rows]);
    }
    if rows.len() % PALETTE_ROWS != 0 {
        return Err(format!("{} colour rows, not whole palettes of {PALETTE_ROWS}", rows.len()));
    }
    let mut palettes = Vec::with_capacity(rows.len() / PALETTE_ROWS);
    while !rows.is_empty() {
        let rest = rows.split_off(PALETTE_ROWS);
        palettes.push(std::mem::replace(&mut rows, rest));
    }
    Ok(palettes)
}

/// Writes a character's picture in each palette (a layer per colour row of the palette) under `name`, and lists it.
fn write_palettes(d: &Disc, data: &Path, path: &str, index: &mut Pictures3d, name: &str, material: &str, palettes: &[Vec<Picture>]) -> Result<(), String> {
    for (p, rows) in palettes.iter().enumerate() {
        write(d, data, path, &in_palette(name, p as u32), rows)?;
    }
    let rows = palettes.first().map_or(0, |rows| rows.len()) as u32;
    index.pictures.push(Entry { name: name.into(), material: material.into(), rows, palettes: palettes.len() as u32 });
    Ok(())
}

/// The path of the first TIM file named `name` in the file table.
fn tim_named(files: &Files, name: &str) -> Option<String> {
    files
        .files
        .iter()
        .find(|f| f.name == name && f.kind == game::PICTURE)
        .map(|f| format!("{}/{}.{}", f.folder, f.name, crate::files::disc_type(&f.kind)))
}

/// The file name (no folder, no type) of `path`.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().and_then(|f| f.split('.').next()).unwrap_or(path)
}

/// Every character kind's texture file, each once, in the kinds' order; then every other picture file of the
/// characters' folder a character library's material names (the characters the game loads by its own code, not
/// through the character table).
fn character_files(d: &Disc) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for kind in crate::tables3d::tables3d(d)?.characters {
        let Some(e) = usize::try_from(kind.texture_file).ok().and_then(|n| d.state.table.get(n)) else { continue };
        let path = e.path();
        if !out.contains(&path) {
            out.push(path);
        }
    }
    for path in crate::models::model_files(d).into_iter().filter(|p| p.starts_with(CHARACTER_FOLDER)) {
        for m in crate::models::library(&d.file(&path)?).map_err(|e| format!("{path}: {e}"))?.materials {
            let tim = format!("{CHARACTER_FOLDER}{}.TIM", m.name);
            if !out.contains(&tim) && d.state.table.iter().any(|e| e.path() == tim) {
                out.push(tim);
            }
        }
    }
    Ok(out)
}

/// The characters' folder on the disc.
pub(crate) const CHARACTER_FOLDER: &str = "CHARA/";

/// Every material of every model library and every chunk's own library.
fn model_materials(d: &Disc) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for path in crate::models::model_files(d) {
        let lib = crate::models::library(&d.file(&path)?).map_err(|e| format!("{path}: {e}"))?;
        names.extend(lib.materials.into_iter().map(|m| m.name));
    }
    for item in crate::chunks::chunks(d) {
        let (_, chunk) = item?;
        names.extend(chunk.library.materials.into_iter().map(|m| m.name));
    }
    Ok(names)
}

/// The items' library's two materials the game gives a place by name when it sets the library up: its program file,
/// and per material the bytes of BODYPROG holding its name (8), the place it is given (8) and the place the picture
/// file of that name was read to (8). Each place: the colour depth, the page, u in words, v, the colour rows' x and y.
const BODYPROG: &str = "1ST/BODYPROG.BIN";
const ITEM_MATERIALS: [(usize, usize, usize); 2] = [
    // TIM00: the common items' place, where ITEM/TIM00.TIM is read to.
    (0x9C8, 0x8_535C, 0x8_450C),
    // BG_ETC: 192 texel rows below where TIM/BG_ETC.TIM is read to (the save point's notebook and pen).
    (0x9D0, 0x8_5364, 0x8_5354),
];
/// Texels a word holds at 4-bit depth.
const TEXELS_A_WORD: u32 = 4;

/// Per item material the game places: its name and the texel its picture starts at in its file (its place's corner
/// less the file's, both in one page of 4-bit texels), as the game adds its place to every texel place of the
/// material's shapes.
fn item_material_corners(d: &Disc) -> Result<Vec<(String, [u32; 2])>, String> {
    let body = crate::disc::program_file(&d.state, BODYPROG)?;
    let get = |at: usize| body.get(at..at + 8).ok_or_else(|| format!("{BODYPROG}: ends before byte {}", at + 8));
    let mut out = Vec::new();
    for (name_at, given_at, read_at) in ITEM_MATERIALS {
        let name = get(name_at)?;
        let name = String::from_utf8_lossy(&name[..name.iter().position(|&b| b == 0).unwrap_or(8)]).into_owned();
        let (given, read) = (get(given_at)?, get(read_at)?);
        if given[0] != 0 || read[0] != 0 || given[1] != read[1] || given[2] < read[2] || given[3] < read[3] {
            return Err(format!("{BODYPROG}: {name}'s place {given:?} is not 4-bit texels in its file's page at {read:?}"));
        }
        let corner = [u32::from(given[2] - read[2]) * TEXELS_A_WORD, u32::from(given[3] - read[3])];
        out.push((name, corner));
    }
    Ok(out)
}

/// The name of a material's picture that starts at `corner` of its file: `<material>_at_<u>_<v>`.
fn at_corner(material: &str, corner: [u32; 2]) -> String {
    format!("{material}_at_{}_{}", corner[0], corner[1])
}

/// The texels of `p` from `corner` to its right and bottom edges.
fn from_corner(p: &Picture, [u, v]: [u32; 2]) -> Result<Picture, String> {
    if u >= p.width || v >= p.height {
        return Err(format!("the corner ({u}, {v}) is outside the {} x {} picture", p.width, p.height));
    }
    let (width, height) = (p.width - u, p.height - v);
    let texels = (v..p.height)
        .flat_map(|y| {
            let at = ((y * p.width + u) * 4) as usize;
            p.texels[at..at + (width * 4) as usize].iter().copied()
        })
        .collect();
    Ok(Picture { width, height, texels })
}

/// What the pictures' conversion did not find.
#[derive(Clone, Debug, Default)]
pub(crate) struct Missing {
    /// Materials no TIM file is named for.
    pub(crate) materials: Vec<String>,
}

/// Writes every picture of the 3D scene and the index; returns the index and what was not found.
pub(crate) fn convert_all(d: &Disc, data: &Path) -> Result<(Pictures3d, Missing), String> {
    let mut index = Pictures3d::default();
    let mut missing = Missing::default();
    let files = crate::files::files(d);
    let item_corners = item_material_corners(d)?;
    let mut characters = BTreeSet::new();
    eprintln!("[p3d] 1: characters...");
    for path in character_files(d)? {
        let material = file_name(&path).to_string();
        let name = CHARACTERS.iter().find(|(_, p)| *p == path).map_or_else(|| material.to_lowercase(), |(n, _)| n.to_string());
        let rows = pictures::from_tim(&d.file(&path)?).map_err(|e| format!("{path}: {e}"))?;
        let palettes = by_palette(rows).map_err(|e| format!("{path}: {e}"))?;
        write_palettes(d, data, &path, &mut index, &name, &material, &palettes)?;
        characters.insert(material);
    }
    eprintln!("[p3d] 2: model_materials...");
    for material in model_materials(d)? {
        if characters.contains(&material) {
            continue;
        }
        // (The drains' water: its picture is baked below.)
        if material == WAVE {
            continue;
        }
        let Some(path) = tim_named(&files, &material) else {
            missing.materials.push(material);
            continue;
        };
        let rows = pictures::from_tim(&d.file(&path)?).map_err(|e| format!("{path}: {e}"))?;
        match item_corners.iter().find(|(m, _)| *m == material) {
            Some(&(_, corner)) if corner != [0, 0] => {
                // The material draws from its place in the file, the file whole stays the effects' picture.
                let cut = rows.iter().map(|p| from_corner(p, corner)).collect::<Result<Vec<_>, _>>().map_err(|e| format!("{path}: {e}"))?;
                write_rows(d, data, &path, &mut index, &at_corner(&material, corner), &material, &cut)?;
                write_rows(d, data, &path, &mut index, &material, "", &rows)?;
            }
            _ => write_rows(d, data, &path, &mut index, &material, &material, &rows)?,
        }
    }
    eprintln!("[p3d] 3: items & effects...");
    for path in crate::items::picture_files() {
        let name = crate::items::picture_name(path);
        if index.named(name).is_some() {
            if tim_named(&files, name).as_deref() != Some(path) {
                return Err(format!("{path}: the picture named {name} is another file's"));
            }
            continue;
        }
        let rows = pictures::from_tim(&d.file(path)?).map_err(|e| format!("{path}: {e}"))?;
        write_rows(d, data, path, &mut index, name, name, &rows)?;
    }
    let effects = d.file(EFFECTS)?;
    let rows = pictures::from_tim(&effects).map_err(|e| format!("{EFFECTS}: {e}"))?;
    for (name, row) in [(FLIES, FLIES_ROW), (BUGS, BUGS_ROW), (GLOW, GLOW_ROW), (SWITCH_GLOW, SWITCH_GLOW_ROW)] {
        let p = rows.get(row).ok_or_else(|| format!("{EFFECTS}: no colour row {row}"))?;
        write_rows(d, data, EFFECTS, &mut index, name, "", std::slice::from_ref(p))?;
    }
    let (width, words) = pictures::tim_words(&effects).map_err(|e| format!("{EFFECTS}: {e}"))?;
    let snow = [(SNOW_NEAR, SNOW_NEAR_ROW)]
        .into_iter()
        .chain(SNOW_BANDS.iter().enumerate().map(|(i, &name)| (name, SNOW_NEAR_ROW + 2 + i)))
        .chain([(SNOW_FAR, SNOW_FAR_ROW)]);
    for (name, row) in snow {
        write_rows(d, data, EFFECTS, &mut index, name, "", &[through_row(width, &words, row)?])?;
    }
    let rain = [(RAIN_FAR, RAIN_FAR_ROW), (RAIN_BAND_1, RAIN_FAR_ROW + 1)]
        .into_iter()
        .chain(RAIN_BANDS.iter().enumerate().map(|(i, &name)| (name, RAIN_FAR_ROW + 2 + i)));
    for (name, row) in rain {
        write_rows(d, data, EFFECTS, &mut index, name, "", &[through_row(width, &words, row)?])?;
    }
    let flame = pictures::from_tim(&d.file(FLAME_FILE)?).map_err(|e| format!("{FLAME_FILE}: {e}"))?;
    if flame.len() != 1 {
        return Err(format!("{FLAME_FILE}: {} colour rows, not one", flame.len()));
    }
    write_rows(d, data, FLAME_FILE, &mut index, FLAME, "", &flame)?;
    let glass = pictures::from_tim(&d.file(GLASS_FILE)?).map_err(|e| format!("{GLASS_FILE}: {e}"))?;
    if glass.len() != 1 {
        return Err(format!("{GLASS_FILE}: {} colour rows, not one", glass.len()));
    }
    write_rows(d, data, GLASS_FILE, &mut index, GLASS, "", &glass)?;
    for (path, names) in [(BOSS_BOLTS_FILE, BOSS_BOLTS), (BOSS_PIECES_FILE, BOSS_PIECES), (BOSS_FLASH_FILE, BOSS_FLASHES)] {
        let rows = pictures::from_tim(&d.file(path)?).map_err(|e| format!("{path}: {e}"))?;
        if rows.len() < names.len() {
            return Err(format!("{path}: {} colour rows, not {}", rows.len(), names.len()));
        }
        for (name, row) in names.iter().zip(&rows) {
            write_rows(d, data, path, &mut index, name, "", std::slice::from_ref(row))?;
        }
    }
    for (file, name) in ENDING_FILES {
        let rows = pictures::from_tim(&d.file(file)?).map_err(|e| format!("{file}: {e}"))?;
        write_rows(d, data, file, &mut index, name, "", std::slice::from_ref(&rows[0]))?;
    }
    let blood = pictures::from_tim(&d.file(BLOOD_FILE)?).map_err(|e| format!("{BLOOD_FILE}: {e}"))?;
    for (name, palette) in BLOOD.into_iter().zip(BLOOD_PALETTES) {
        let p = blood.get(palette as usize).ok_or_else(|| format!("{BLOOD_FILE}: no colour row {palette}"))?;
        write_rows(d, data, BLOOD_FILE, &mut index, name, "", std::slice::from_ref(p))?;
    }
    let shape = blood.get(BLOOD_SHAPE_ROW).ok_or_else(|| format!("{BLOOD_FILE}: no colour row {BLOOD_SHAPE_ROW}"))?;
    write_rows(d, data, BLOOD_FILE, &mut index, BLOOD_SHAPE, "", std::slice::from_ref(shape))?;
    for (name, row) in [(SLIME, SLIME_ROW), (GUNFIRE, GUNFIRE_ROW), (SHIMMER_WATER, SHIMMER_WATER_ROW)] {
        let p = blood.get(row).ok_or_else(|| format!("{BLOOD_FILE}: no colour row {row}"))?;
        write_rows(d, data, BLOOD_FILE, &mut index, name, "", std::slice::from_ref(p))?;
    }
    let strands = pictures::from_tim(&d.file(STRANDS_FILE)?).map_err(|e| format!("{STRANDS_FILE}: {e}"))?;
    write_rows(d, data, STRANDS_FILE, &mut index, STRANDS, "", &strands[..1])?;
    let ground = d.file(DIRT_FILE)?;
    let (width, words) = pictures::tim_words(&ground).map_err(|e| format!("{DIRT_FILE}: {e}"))?;
    let colours = pictures::tim_colours(&ground).map_err(|e| format!("{DIRT_FILE}: {e}"))?;
    let row = colours.get(DIRT_ROW * 16..(DIRT_ROW + 1) * 16).ok_or_else(|| format!("{DIRT_FILE}: no colour row {DIRT_ROW}"))?;
    let (adding, subtracting) = dirt_colours(row);
    write_rows(d, data, DIRT_FILE, &mut index, DIRT_ADD, "", &[through_colours(width, &words, &adding)])?;
    write_rows(d, data, DIRT_FILE, &mut index, DIRT_SUBTRACT, "", &[through_colours(width, &words, &subtracting)])?;
    let rubble = d.file(RUBBLE_FILE)?;
    let (width, words) = pictures::tim_words(&rubble).map_err(|e| format!("{RUBBLE_FILE}: {e}"))?;
    write_rows(d, data, RUBBLE_FILE, &mut index, DIRT_RUBBLE, "", &[through_colours(width, &words, &rubble_colours())])?;
    for (file, name) in SCREEN_FILES.into_iter().zip(SCREENS) {
        let rows = pictures::from_tim(&d.file(file)?).map_err(|e| format!("{file}: {e}"))?;
        write_rows(d, data, file, &mut index, name, "", &rows)?;
    }
    let acid = pictures::from_tim(&d.file(ACID_FILE)?).map_err(|e| format!("{ACID_FILE}: {e}"))?;
    if acid.len() != 2 {
        return Err(format!("{ACID_FILE}: {} colour rows, not two", acid.len()));
    }
    write_rows(d, data, ACID_FILE, &mut index, ACID_ADD, "", std::slice::from_ref(&acid[0]))?;
    write_rows(d, data, ACID_FILE, &mut index, ACID_SUBTRACT, "", std::slice::from_ref(&acid[1]))?;
    for (file, names) in [(WATER_FILE, [WATER_DROPS, WATER_SHEET]), (FIRE_FILE, [FIRE_FLAKES, FIRE_SMOKE])] {
        let rows = pictures::from_tim(&d.file(file)?).map_err(|e| format!("{file}: {e}"))?;
        for (row, name) in names.into_iter().enumerate() {
            let p = rows.get(row).ok_or_else(|| format!("{file}: no colour row {row}"))?;
            write_rows(d, data, file, &mut index, name, "", std::slice::from_ref(p))?;
        }
    }
    let shine = pictures::from_tim(&d.file(SHINE_FILE)?).map_err(|e| format!("{SHINE_FILE}: {e}"))?;
    let glow = shine.first().ok_or_else(|| format!("{SHINE_FILE}: no colour row"))?;
    write_rows(d, data, SHINE_FILE, &mut index, SHINE, "", std::slice::from_ref(glow))?;
    eprintln!("[p3d] 4: wave & beam...");
    let wave = pictures::from_tim(&d.file(WAVE_FILE)?).map_err(|e| format!("{WAVE_FILE}: {e}"))?;
    let [source, reflection] = wave.as_slice() else { return Err(format!("{WAVE_FILE}: {} colour rows, not two", wave.len())) };
    write_rows(d, data, WAVE_FILE, &mut index, WAVE_REFLECTION, "", std::slice::from_ref(reflection))?;
    write_rows(d, data, WAVE_FILE, &mut index, WAVE, WAVE, &wave_layers(source))?;
    let ground = pictures::from_tim(&d.file(GROUND_FILE)?).map_err(|e| format!("{GROUND_FILE}: {e}"))?;
    write_rows(d, data, GROUND_FILE, &mut index, GROUND_CRACKS, "", &ground)?;
    let beam = d.file(BEAM_FILE)?;
    let (width, mut words) = pictures::tim_words(&beam).map_err(|e| format!("{BEAM_FILE}: {e}"))?;
    let colours = pictures::tim_colours(&beam).map_err(|e| format!("{BEAM_FILE}: {e}"))?;
    let colours: [u16; 16] = colours.get(..16).and_then(|c| c.try_into().ok()).ok_or_else(|| format!("{BEAM_FILE}: no colour row"))?;
    let mut layers = Vec::new();
    for layer in 0..BEAM_LAYERS {
        if layer > 0 {
            words = blurred(width, &words);
        }
        layers.push(through_colours(width, &words, &colours));
    }
    write_rows(d, data, BEAM_FILE, &mut index, BEAM, "", &layers)?;
    // Names apart even where a file system does not tell small letters from capitals.
    let mut seen = BTreeSet::new();
    for e in &index.pictures {
        for p in 0..e.palettes {
            if !seen.insert(in_palette(&e.name, p).to_lowercase()) {
                return Err(format!("two pictures named {} (small letters or capitals)", in_palette(&e.name, p)));
            }
        }
    }
    eprintln!("[p3d] 5: writing index...");
    write_record(data, INDEX, &mut index).map_err(|e| format!("pictures3d/{INDEX}: {e}"))?;
    Ok((index, missing))
}

/// Writes every picture of the 3D scene and the index; returns the index.
pub(crate) fn convert(d: &Disc, data: &Path) -> Result<Pictures3d, String> {
    Ok(convert_all(d, data)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::named::read_record;

    /// A 16-bit colour of the file, worked out by hand: each channel c << 3 | c >> 2, alpha by the see-through bit.
    fn by_hand(w: u16) -> [u8; 4] {
        if w == 0 {
            return [0, 0, 0, 0];
        }
        let c = |s: u16| ((w >> s & 31) * 8 + (w >> s & 31) / 4) as u8;
        [c(0), c(5), c(10), if w & 0x8000 != 0 { 128 } else { 255 }]
    }

    /// The texel at (x, y) of layer `layer`.
    fn texel(p: &Layers, layer: u32, x: u32, y: u32) -> [u8; 4] {
        let at = (((layer * p.height + y) * p.width + x) * 4) as usize;
        [p.texels[at], p.texels[at + 1], p.texels[at + 2], p.texels[at + 3]]
    }

    fn picture(data: &Path, name: &str) -> Layers {
        read_record(data, name).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The pictures from the player's disc: a material picture and the snowflake's eight against their colours worked
    /// out from the files' bytes, and the index.
    #[test]
    fn opening_pictures() {
        let disc = crate::disc::test_disc();
        let data = std::env::temp_dir().join(format!("sh-convert-pictures3d-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let (written, missing) = convert_all(disc, &data).unwrap();
        let index: Pictures3d = read_record(&data, INDEX).unwrap();
        assert_eq!(index, written);
        eprintln!("{} pictures; materials with no picture file: {:?}", index.pictures.len(), missing.materials);

        // The town's materials: 170 at least, each the TIM of its name; THR0001F's file worked out by hand, a layer
        // per colour row.
        assert!(index.pictures.iter().filter(|e| e.material.starts_with("THR")).count() >= 170);
        let tim = disc.file("BG/THR0001F.TIM").unwrap();
        let u16_at = |a: usize| u16::from_le_bytes([tim[a], tim[a + 1]]);
        assert_eq!(u16_at(4), 8, "4-bit pixels with colour rows");
        let rows = u16_at(18) as usize;
        let pixels = 8 + 12 + rows * 32;
        let width = u16_at(pixels + 8) as usize;
        let e = index.of_material("THR0001F").unwrap();
        assert_eq!((e.name.as_str(), e.rows as usize), ("THR0001F", rows));
        let p = picture(&data, "THR0001F");
        assert_eq!((p.width as usize, p.height, p.layers as usize), (width * 4, 256, rows));
        for row in [0, rows - 1] {
            for (x, y) in [(0usize, 0usize), (17, 3), (100, 200), (width * 4 - 1, 255)] {
                let w = u16_at(pixels + 12 + (y * width + x / 4) * 2);
                let colour = u16_at(20 + (row * 16 + (w >> (x % 4 * 4) & 15) as usize) * 2);
                assert_eq!(texel(&p, row as u32, x as u32, y as u32), by_hand(colour), "THR0001F row {row} at ({x}, {y})");
            }
        }

        // The snowflake: BG_ETC's texels at u 0-7, v 112-116 through the colours its pixel rows 96-103 begin with.
        let etc = disc.file(EFFECTS).unwrap();
        let u16_at = |a: usize| u16::from_le_bytes([etc[a], etc[a + 1]]);
        let pixels = 8 + 12 + 16 * 11 * 2;
        let width = u16_at(pixels + 8) as usize;
        let word = |x: usize, y: usize| u16_at(pixels + 12 + (y * width + x) * 2);
        let snow: [(&str, usize); 8] = [
            (SNOW_NEAR, 96),
            ("snow_band_2", 98),
            ("snow_band_3", 99),
            ("snow_band_4", 100),
            ("snow_band_5", 101),
            ("snow_band_6", 102),
            ("snow_band_7", 103),
            (SNOW_FAR, 103),
        ];
        for (name, row) in snow {
            let p = picture(&data, name);
            assert_eq!((p.width, p.height, p.layers), (128, 256, 1), "{name}");
            for y in 112..=116 {
                for x in 0..8 {
                    let index = word(x / 4, y) >> (x % 4 * 4) & 15;
                    assert_eq!(texel(&p, 0, x as u32, y as u32), by_hand(word(index as usize, row)), "{name} at ({x}, {y})");
                }
            }
        }
        // Worked from the file: the near one's texel (4, 112) is colour 0xEF7B, band 2's (1, 112) 0xD294, the far
        // one's (1, 112) 0x8C63; (3, 112) is colour 0, Clear.
        let snow_texel = |name: &str, x, y| texel(&picture(&data, name), 0, x, y);
        assert_eq!(snow_texel(SNOW_NEAR, 4, 112), [222, 222, 222, 128]);
        assert_eq!(snow_texel("snow_band_2", 1, 112), [165, 165, 165, 128]);
        assert_eq!(snow_texel(SNOW_FAR, 1, 112), [24, 24, 24, 128]);
        assert_eq!(snow_texel(SNOW_NEAR, 3, 112), [0, 0, 0, 0]);

        // The rain: BG_ETC's texels at u 10-31, v 112-128 through the colours its pixel rows 104-111 begin
        // with (105 the beams' alone); a streak texel (u 10-13) and a ring texel (u 16-31) of the far one and band 3 by hand.
        let rain: [(&str, usize); 8] = [
            (RAIN_FAR, 104),
            (RAIN_BAND_1, 105),
            ("rain_band_2", 106),
            ("rain_band_3", 107),
            ("rain_band_4", 108),
            ("rain_band_5", 109),
            ("rain_band_6", 110),
            ("rain_band_7", 111),
        ];
        for (name, row) in rain {
            let p = picture(&data, name);
            assert_eq!((p.width, p.height), (128, 256), "{name}");
            assert_eq!(index.named(name).map(|e| (e.material.as_str(), e.rows)), Some(("", 1)), "{name}");
            for y in 112..=128 {
                for x in 10..=31 {
                    let index = word(x / 4, y) >> (x % 4 * 4) & 15;
                    assert_eq!(texel(&p, 0, x as u32, y as u32), by_hand(word(index as usize, row)), "{name} at ({x}, {y})");
                }
            }
        }
        // Worked from the file: the streak's texel (11, 120) and the ring's (18, 118), far and band 3.
        assert_eq!(snow_texel(RAIN_FAR, 11, 120), [90, 90, 107, 128]);
        assert_eq!(snow_texel(RAIN_FAR, 18, 118), [82, 82, 99, 128]);
        assert_eq!(snow_texel("rain_band_3", 11, 120), [74, 74, 90, 128]);
        assert_eq!(snow_texel("rain_band_3", 18, 118), [66, 66, 82, 128]);

        // The lamps' glow: BG_ETC's texels at u 0-63, v 128-191 through its colour row 2 (the file's colour words
        // 32-47), worked out by hand from the file's bytes; one row in the index.
        let glow = picture(&data, GLOW);
        assert_eq!((glow.width, glow.height, glow.layers), (128, 256, 1));
        assert_eq!(index.named(GLOW).map(|e| (e.material.as_str(), e.rows)), Some(("", 1)));
        let colour_word = |row: usize, i: usize| u16_at(20 + (row * 16 + i) * 2);
        let mut kinds = BTreeSet::new();
        for y in 128..=191 {
            for x in 0..=63 {
                let index = word(x / 4, y) >> (x % 4 * 4) & 15;
                let want = by_hand(colour_word(2, index as usize));
                kinds.insert(want[3]);
                assert_eq!(texel(&glow, 0, x as u32, y as u32), want, "glow at ({x}, {y})");
            }
        }
        assert!(kinds.len() > 1, "the glow's texels are not all one kind: {kinds:?}");
        // The flies' and the bugs' pictures are still their rows 0 and 1.
        for (name, row) in [(FLIES, 0), (BUGS, 1)] {
            let p = picture(&data, name);
            for (x, y) in [(5usize, 245usize), (70, 250), (40, 160)] {
                let index = word(x / 4, y) >> (x % 4 * 4) & 15;
                assert_eq!(texel(&p, 0, x as u32, y as u32), by_hand(colour_word(row, index as usize)), "{name} at ({x}, {y})");
            }
        }

        // The characters by their files' rows: Harry, Cheryl and the grey children by the game's names (their files
        // hold 15, 10 and 4 rows, one palette each); every character's picture lists its palettes.
        let rows_of = |name: &str| index.named(name).map(|e| (e.material.as_str(), e.rows, e.palettes));
        assert_eq!(rows_of(HARRY), Some(("HERO", 15, 1)));
        assert_eq!(rows_of(CHERYL), Some(("SRL", 10, 1)));
        assert_eq!(rows_of(GREY_CHILD), Some(("CLD3", 4, 1)));
        assert_eq!(rows_of("bos2"), Some(("BOS2", 16, 2)));
        for name in [FLIES, BUGS, GLOW, FLAME] {
            assert_eq!(rows_of(name), Some(("", 1, 1)), "{name}");
        }
        // Harry's palette 0 picture against HERO's texels through its colour rows 0 and 14, by hand.
        let hero = disc.file("CHARA/HERO.TIM").unwrap();
        let u16_at = |a: usize| u16::from_le_bytes([hero[a], hero[a + 1]]);
        let pixels = 8 + 12 + 15 * 32;
        let (width, height) = (u16_at(pixels + 8) as usize, u16_at(pixels + 10) as u32);
        let p = picture(&data, HARRY);
        assert_eq!((p.width as usize, p.height, p.layers), (width * 4, height, 15));
        for row in [0usize, 14] {
            for (x, y) in [(0usize, 0usize), (33, 17), (width * 4 - 1, height as usize - 1)] {
                let w = u16_at(pixels + 12 + (y * width + x / 4) * 2);
                let colour = u16_at(20 + (row * 16 + (w >> (x % 4 * 4) & 15) as usize) * 2);
                assert_eq!(texel(&p, row as u32, x as u32, y as u32), by_hand(colour), "harry row {row} at ({x}, {y})");
            }
        }
        assert!(read_record::<Layers>(&data, &in_palette(HARRY, 1)).is_err(), "no palette 1 for Harry");
        let (acid_add, acid_subtract) = (picture(&data, ACID_ADD), picture(&data, ACID_SUBTRACT));
        assert_eq!((acid_add.width, acid_add.height), (128, 128));
        assert_eq!((acid_subtract.width, acid_subtract.height), (128, 128));
        assert_ne!(acid_add.texels, acid_subtract.texels, "its two colour rows");
        let flame = picture(&data, FLAME);
        assert_eq!((flame.width, flame.height), (64, 64));
        // The room of screens' three pictures, a layer per colour row of each file.
        for (name, size) in SCREENS.into_iter().zip([(256, 256, 3), (256, 256, 2), (256, 128, 2)]) {
            let p = picture(&data, name);
            assert_eq!((p.width, p.height, p.layers), size, "{name}");
        }

        // The items' materials (BG/BG_ITEM.PLM): TIM00 by ITEM/TIM00.TIM's 16 rows from its corner, BG_ETC by
        // TIM/BG_ETC.TIM's 11 from 192 texel rows down (the game's place for it); the file whole is the effects'.
        assert_eq!(index.of_material("TIM00").map(|e| (e.name.as_str(), e.rows, e.palettes)), Some(("TIM00", 16, 1)));
        assert_eq!(index.of_material("BG_ETC").map(|e| (e.name.as_str(), e.rows, e.palettes)), Some(("BG_ETC_at_0_192", 11, 1)));
        assert_eq!(index.named("BG_ETC").map(|e| (e.material.as_str(), e.rows)), Some(("", 11)));
        let (whole, cut) = (picture(&data, "BG_ETC"), picture(&data, "BG_ETC_at_0_192"));
        assert_eq!((whole.width, whole.height, cut.width, cut.height, cut.layers), (128, 256, 128, 64, 11));
        for (layer, x, y) in [(9, 0, 0), (9, 40, 17), (10, 63, 31), (10, 127, 63)] {
            assert_eq!(texel(&cut, layer, x, y), texel(&whole, layer, x, y + 192), "row {layer} at ({x}, {y})");
        }
        let tim = disc.file("ITEM/TIM00.TIM").unwrap();
        let u16_at = |a: usize| u16::from_le_bytes([tim[a], tim[a + 1]]);
        assert_eq!((u16_at(4), u16_at(18)), (8, 16), "4-bit pixels, 16 colour rows");
        let pixels = 8 + 12 + 16 * 32;
        let (width, height) = (u16_at(pixels + 8) as usize, u16_at(pixels + 10) as usize);
        let p = picture(&data, "TIM00");
        assert_eq!((p.width as usize, p.height as usize, p.layers), (width * 4, height, 16));
        for row in [0usize, 15] {
            for (x, y) in [(0usize, 0usize), (37, 11), (130, 77), (201, 190), (width * 4 - 1, height - 1)] {
                let w = u16_at(pixels + 12 + (y * width + x / 4) * 2);
                let colour = u16_at(20 + (row * 16 + (w >> (x % 4 * 4) & 15) as usize) * 2);
                assert_eq!(texel(&p, row as u32, x as u32, y as u32), by_hand(colour), "TIM00 row {row} at ({x}, {y})");
            }
        }
        // BG_ETC's material picture's layer 2 is the glow's picture (the same file through the same row).
        let etc = picture(&data, "BG_ETC");
        let layer = (etc.width * etc.height * 4) as usize;
        assert_eq!(&etc.texels[2 * layer..3 * layer], &glow.texels[..]);

        // The blood: six pictures listed, one row each; blood_0 and blood_6 against BLD.TIM's texels through its
        // colour rows 0 and 6, worked out by hand from the file's bytes.
        for name in BLOOD {
            assert_eq!(index.named(name).map(|e| (e.material.as_str(), e.rows, e.palettes)), Some(("", 1, 1)), "{name}");
        }
        let bld = disc.file(BLOOD_FILE).unwrap();
        let u16_at = |a: usize| u16::from_le_bytes([bld[a], bld[a + 1]]);
        assert_eq!((u16_at(4), u16_at(16), u16_at(18)), (8, 16, 16), "4-bit pixels, 16 colours a row, 16 rows");
        let pixels = 8 + 12 + 16 * 32;
        let (width, height) = (u16_at(pixels + 8) as usize, u16_at(pixels + 10) as usize);
        assert_eq!((width * 4, height), (256, 256));
        let mut kinds = BTreeSet::new();
        for (name, row) in [("blood_0", 0usize), ("blood_6", 6)] {
            let p = picture(&data, name);
            assert_eq!((p.width as usize, p.height as usize), (width * 4, height), "{name}");
            for y in (0..height).step_by(3) {
                for x in (0..width * 4).step_by(5) {
                    let w = u16_at(pixels + 12 + (y * width + x / 4) * 2);
                    let colour = u16_at(20 + (row * 16 + (w >> (x % 4 * 4) & 15) as usize) * 2);
                    let want = by_hand(colour);
                    kinds.insert(want[3]);
                    assert_eq!(texel(&p, 0, x as u32, y as u32), want, "{name} at ({x}, {y})");
                }
            }
        }
        assert!(kinds.len() > 1, "the blood's texels are not all one kind: {kinds:?}");
        assert_ne!(picture(&data, "blood_0").texels, picture(&data, "blood_6").texels);

        // The blood's shape: listed, one row; its colour row 2 by hand from the file's bytes is fifteen times one
        // see-through grey (16, 16, 16 of 31) and Clear last; its texels against BLD.TIM's through that row.
        assert_eq!(index.named(BLOOD_SHAPE).map(|e| (e.material.as_str(), e.rows, e.palettes)), Some(("", 1, 1)));
        let row2: Vec<u16> = (0..16).map(|i| u16_at(20 + (2 * 16 + i) * 2)).collect();
        assert!(row2[..15].iter().all(|&w| w == 0x8000 | 16 << 10 | 16 << 5 | 16), "{row2:04x?}");
        assert_eq!(row2[15], 0);
        assert_eq!(by_hand(row2[0]), [132, 132, 132, 128]);
        let shape = picture(&data, BLOOD_SHAPE);
        assert_eq!((shape.width as usize, shape.height as usize), (width * 4, height));
        let mut shape_kinds = BTreeSet::new();
        for y in 0..height {
            for x in 0..width * 4 {
                let w = u16_at(pixels + 12 + (y * width + x / 4) * 2);
                let want = by_hand(row2[(w >> (x % 4 * 4) & 15) as usize]);
                shape_kinds.insert(want);
                assert_eq!(texel(&shape, 0, x as u32, y as u32), want, "blood_shape at ({x}, {y})");
            }
        }
        assert_eq!(shape_kinds, BTreeSet::from([[0, 0, 0, 0], [132, 132, 132, 128]]));

        // The map's own effects' pictures: their sizes, and the wave's layers.
        for (name, size) in [(WATER_DROPS, (128, 128)), (WATER_SHEET, (128, 128)), (FIRE_FLAKES, (128, 136)), (FIRE_SMOKE, (128, 136)), (SHINE, (128, 128)), (WAVE_REFLECTION, (128, 64))] {
            let p = picture(&data, name);
            assert_eq!(((p.width, p.height), p.layers), (size, 1), "{name}");
            assert_eq!(index.named(name).map(|e| (e.material.as_str(), e.rows)), Some(("", 1)), "{name}");
        }
        assert_ne!(picture(&data, WATER_DROPS).texels, picture(&data, WATER_SHEET).texels);
        let wave = picture(&data, WAVE);
        assert_eq!((wave.width, wave.height, wave.layers), (32, 256, WAVE_LAYERS));
        assert_eq!(index.of_material(WAVE).map(|e| (e.name.as_str(), e.rows)), Some((WAVE, WAVE_LAYERS)));
        assert!(!missing.materials.iter().any(|m| m == WAVE), "the drains' water has its picture");
        // A pixel of the wave's last rows has a picture; rows above them are nothing.
        assert_eq!(texel(&wave, 3, 0, 0), [0, 0, 0, 0]);
        // Every texel of its last rows is see-through in every layer, as every colour of the file's row is: one answer
        // to the card's cut-out check of a part (Resources::part_whole) whichever layer it is first drawn from.
        for layer in 0..WAVE_LAYERS {
            for y in 224..256 {
                for x in 0..32 {
                    assert_eq!(texel(&wave, layer, x, y)[3], 128, "layer {layer} at ({x}, {y})");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The beam's blur by hand: a lone texel of colour 8 spreads 1 to the 8 around it and leaves its own place 0; a
    /// texel at the edge counts what is off it as 0.
    #[test]
    fn the_beams_blur() {
        let mut words = vec![0u16; 2 * 4];
        words[1 * 2] = 8 << 8;
        let out = blurred(2, &words);
        let at = |x: usize, y: usize| out[y * 2 + x / 4] >> (x % 4 * 4) & 0xF;
        assert_eq!((at(2, 1), at(1, 0), at(3, 2), at(2, 0), at(4, 1)), (0, 1, 1, 1, 0));
        let full = blurred(2, &[0xFFFF; 8]);
        assert_eq!((full[0] & 0xF, full[2] >> 4 & 0xF), ((3 * 15 + 7) >> 3, (8 * 15 + 7) >> 3));
    }

    /// Every layer of the wave clears the same texels, whatever of the source is Clear: a pixel once written stays, and
    /// the second round's steps write where the first round's did. The card's cut-out check of a part, made once on
    /// whichever layer it was first drawn from (Resources::part_whole), so holds for every layer the step picks.
    #[test]
    fn every_wave_layer_clears_the_same_texels() {
        let (w, h) = (128usize, 64usize);
        let mut texels = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                // Clear in scattered places (both scrolls read some), solid or see-through elsewhere.
                let a = match (x * 7 + y * 13) % 11 {
                    0 | 5 => pictures::CLEAR,
                    3 => pictures::SEE_THROUGH,
                    _ => pictures::SOLID,
                };
                texels[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[16, 16, 16, a]);
            }
        }
        let layers = wave_layers(&Picture { width: w as u32, height: h as u32, texels });
        let marks = |p: &Picture| p.texels.iter().skip(3).step_by(4).map(|&a| a == pictures::CLEAR).collect::<Vec<_>>();
        let first = marks(&layers[0]);
        assert!(layers.iter().all(|l| marks(l) == first), "a layer clears texels another draws");
    }

    /// The wave baked a step at a time: each step's first layer from (0, t), its second from (s, 8), its see-through texels
    /// added and held at 31 a channel, its other texels replacing; Clear texels write nothing; the layers named by step
    /// modulo 128.
    #[test]
    fn the_wave_is_baked_step_by_step() {
        let (w, h) = (128usize, 64usize);
        let mut texels = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                // A solid checker of two 5-bit greys; rows 8 to 39 of the first 64 columns see-through, adding 1.
                let grey = ((x + y) % 2) as u8 * 8 + 8;
                let t = if (8..40).contains(&y) && x < 64 { [8, 8, 8, 128] } else { [grey, grey, grey, 255] };
                texels[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&t);
            }
        }
        let source = Picture { width: w as u32, height: h as u32, texels };
        let layers = wave_layers(&source);
        assert_eq!(layers.len() as u32, WAVE_LAYERS);
        // Step 10: t = 5, s = 2 (11 / 4 % 32). The second layer's see-through texel at (s + 5, 8 + 3) adds 1 to the first
        // layer's 5-bit value at (5, 3 + t = 8): the first layer's is the see-through row 8 itself, value 1; the pixel
        // is see-through as the texel last written there.
        let l = &layers[10];
        assert_eq!((l.width, l.height), (32, 256));
        let at = |x: usize, y: usize| (((y + 224) * 32 + x) * 4) as usize;
        let texel = |p: &Picture, x: usize, y: usize| p.texels[at(x, y)];
        assert_eq!(texel(l, 5, 3), (2 << 3 | 2 >> 2) as u8, "1 from the first layer, 1 added");
        assert_eq!(l.texels[at(5, 3) + 3], 128, "see-through");
        // The rows above 224 are Clear.
        assert_eq!(l.texels[0..4], [0, 0, 0, 0]);
    }

    /// A character's file of 32 colour rows (BOS2) by palette: palette 0's layer r the file's row r, palette 1's the
    /// file's row r + 16, worked out by hand from the file's bytes; the index lists 16 rows and 2 palettes.
    #[test]
    fn palettes_of_a_characters_file() {
        let disc = crate::disc::test_disc();
        let tim = disc.file("CHARA/BOS2.TIM").unwrap();
        let u16_at = |a: usize| u16::from_le_bytes([tim[a], tim[a + 1]]);
        assert_eq!((u16_at(16), u16_at(18)), (16, 32), "16 colours a row, 32 rows");
        let data = std::env::temp_dir().join(format!("sh-convert-pictures3d-palettes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let mut index = Pictures3d::default();
        let palettes = by_palette(pictures::from_tim(&tim).unwrap()).unwrap();
        write_palettes(&disc, &data, "CHARA/BOS2.TIM", &mut index, "bos2", "BOS2", &palettes).unwrap();
        assert_eq!(index.named("bos2").map(|e| (e.material.as_str(), e.rows, e.palettes)), Some(("BOS2", 16, 2)));
        let pixels = 8 + 12 + 32 * 32;
        let (width, height) = (u16_at(pixels + 8) as usize, u16_at(pixels + 10) as usize);
        let mut differs = false;
        for (palette, row) in [(0usize, 0usize), (0, 15), (1, 0), (1, 7), (1, 15)] {
            let name = in_palette("bos2", palette as u32);
            let p = picture(&data, &name);
            assert_eq!((p.width as usize, p.height as usize, p.layers), (width * 4, height, 16), "{name}");
            for y in (0..height).step_by(7) {
                for x in (0..width * 4).step_by(5) {
                    let w = u16_at(pixels + 12 + (y * width + x / 4) * 2);
                    let index = (w >> (x % 4 * 4) & 15) as usize;
                    let file_row = row + 16 * palette;
                    let colour = u16_at(20 + (file_row * 16 + index) * 2);
                    assert_eq!(texel(&p, row as u32, x as u32, y as u32), by_hand(colour), "{name} row {row} at ({x}, {y})");
                    differs |= palette == 1 && colour != u16_at(20 + (row * 16 + index) * 2);
                }
            }
        }
        assert!(differs, "palette 1's colours are not palette 0's");
        assert!(read_record::<Layers>(&data, &in_palette("bos2", 2)).is_err());
        assert!(by_palette(pictures::from_tim(&crate::disc::test_disc().file("CHARA/PRS.TIM").unwrap()).unwrap()).unwrap().len() == 3);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_characters_files() {
        let files = crate::files::files(crate::disc::test_disc());
        let numbers: Vec<_> = CHARACTERS.iter().map(|(_, path)| crate::files::number(&files, path)).collect();
        assert_eq!(numbers, [Some(1423), Some(1459), Some(1399)]);
        assert_eq!(crate::files::number(&files, EFFECTS), Some(1799));
        // The items' materials' files: the first TIM of each name in the file table.
        assert_eq!(tim_named(&files, "TIM00").as_deref(), Some("ITEM/TIM00.TIM"));
        assert_eq!(crate::files::number(&files, "ITEM/TIM00.TIM"), Some(1505));
        assert_eq!(tim_named(&files, "BG_ETC").as_deref(), Some(EFFECTS));
        // The places the game gives them: TIM00 its file's own, BG_ETC 192 rows below its file's.
        let corners = item_material_corners(crate::disc::test_disc()).unwrap();
        assert_eq!(corners, [("TIM00".to_string(), [0, 0]), ("BG_ETC".to_string(), [0, 192])]);
        assert_eq!(crate::files::number(&files, FLAME_FILE), Some(1846));
        assert_eq!(crate::files::number(&files, BLOOD_FILE), Some(1802));
        // Every character kind's texture file, the three the game names among them.
        let chars = character_files(crate::disc::test_disc()).unwrap();
        for (_, path) in CHARACTERS {
            assert!(chars.iter().any(|p| p == path), "{path}");
        }
    }
}
