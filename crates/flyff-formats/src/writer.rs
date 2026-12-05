//! Writers for the world's binary files (step 2 of the world tools, `notes/world-tools.md`): object records,
//! `.dyo` and `.lnd`, the inverse of [`crate::objects`], [`crate::dyo`] and [`crate::lnd`]. Each writes the
//! parsed model back in the layout it was read from (the ctrl element in its on-disk variant, the optional
//! `.lnd` sections only when the file had them), so `parse` then `write` gives the original bytes; the corpus
//! round trip (`tools/editor`, `world_files_round_trip`) checks that over every world of both data sets.
//!
//! Fixed `char[N]` strings are written zero-padded: the readers keep the bytes up to the first NUL only. ATools'
//! save code (the reference, `notes/world-tools-atools.md`) pads the same way.

use crate::FormatKind;
use crate::dyo::DyoFile;
use crate::error::{ErrorKind, FormatError};
use crate::lnd::{HEIGHT_COUNT, LIGHTMAP_TEXELS, LandFile, Layers, PATCH_COUNT};
use crate::objects::{
    CTRL_ELEM_SIZE, CTRL_VERSION_FULL, CTRL_VERSION_JOBS16, CtrlElemDef, MoverExt, ObjBase, ObjExt,
    ObjRecord,
};
use crate::raw::RawStr;

/// A little-endian byte sink.
#[derive(Debug, Default, Clone)]
pub struct ByteWriter {
    buf: Vec<u8>,
}

impl ByteWriter {
    /// An empty writer.
    pub fn new() -> ByteWriter {
        ByteWriter::default()
    }

    /// The bytes written.
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    /// Bytes written so far.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// `true` before the first write.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Appends raw bytes.
    pub fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }

    /// Appends a byte.
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    /// Appends a `u16`.
    pub fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }

    /// Appends a `u32`.
    pub fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    /// Appends an `i32`.
    pub fn i32(&mut self, v: i32) {
        self.bytes(&v.to_le_bytes());
    }

    /// Appends an `f32` (exact bits).
    pub fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }

    /// Appends three `f32`.
    pub fn vec3(&mut self, v: [f32; 3]) {
        for c in v {
            self.f32(c);
        }
    }

    /// Appends `s` in a `char[n]` field, zero-padded. Errors when `s` does not fit with its NUL.
    pub fn fixed_str(&mut self, s: &RawStr, n: usize, kind: FormatKind) -> Result<(), FormatError> {
        let b = s.as_bytes();
        if b.len() >= n {
            return Err(FormatError::new(
                kind,
                self.len(),
                ErrorKind::InvalidValue {
                    field: "fixed string length",
                    value: b.len() as i64,
                },
            ));
        }
        self.bytes(b);
        self.buf.resize(self.buf.len() + (n - b.len()), 0);
        Ok(())
    }
}

/// `CObj::Write`: the 60-byte base.
pub fn write_base(w: &mut ByteWriter, b: &ObjBase) {
    w.f32(b.angle);
    w.vec3(b.axis);
    w.vec3(b.pos_stored);
    w.vec3(b.scale);
    w.u32(b.type_dup);
    w.u32(b.index);
    w.u32(b.motion);
    w.u32(b.ai_interface);
    w.u32(b.ai2);
}

/// `CMover::Write`: the 136-byte tail.
pub fn write_mover(w: &mut ByteWriter, m: &MoverExt, kind: FormatKind) -> Result<(), FormatError> {
    w.fixed_str(&m.name, 64, kind)?;
    w.fixed_str(&m.dialog, 32, kind)?;
    w.fixed_str(&m.character_key, 32, kind)?;
    w.u32(m.belligerence);
    w.u32(m.extra_flag);
    Ok(())
}

/// The 432-byte image of a ctrl element (the inverse of [`CtrlElemDef::from_bytes`]).
pub fn ctrl_elem_bytes(e: &CtrlElemDef, kind: FormatKind) -> Result<Vec<u8>, FormatError> {
    let mut w = ByteWriter::new();
    for v in [
        e.set,
        e.set_item,
        e.set_level,
        e.set_quest_num,
        e.set_flag_num,
        e.set_gender,
    ] {
        w.u32(v);
    }
    for v in e.set_job {
        w.u32(v);
    }
    w.u32(e.set_endu);
    w.u32(e.min_item_num);
    w.u32(e.max_item_num);
    for v in e
        .inside_item_kind
        .iter()
        .chain(&e.inside_item_per)
        .chain(&e.mon_res_kind)
        .chain(&e.mon_res_num)
        .chain(&e.mon_act_attack)
    {
        w.u32(*v);
    }
    w.u32(e.trap_oper_type);
    w.u32(e.trap_random_per);
    w.u32(e.trap_delay);
    for v in e.trap_kind.iter().chain(&e.trap_level) {
        w.u32(*v);
    }
    w.fixed_str(&e.link_ctrl_key, 64, kind)?;
    w.fixed_str(&e.ctrl_key, 64, kind)?;
    for v in [
        e.set_quest_num1,
        e.set_flag_num1,
        e.set_quest_num2,
        e.set_flag_num2,
        e.set_item_count,
        e.tele_world_id,
        e.tele_x,
        e.tele_y,
        e.tele_z,
    ] {
        w.u32(v);
    }
    let b = w.into_bytes();
    debug_assert_eq!(b.len(), CTRL_ELEM_SIZE);
    Ok(b)
}

/// The ctrl element in the on-disk variant `version` names (the inverse of [`CtrlElemDef::read`]).
fn write_ctrl(
    w: &mut ByteWriter,
    version: u32,
    e: &CtrlElemDef,
    kind: FormatKind,
) -> Result<(), FormatError> {
    let image = ctrl_elem_bytes(e, kind)?;
    let part = |r: core::ops::Range<usize>| {
        image.get(r).ok_or_else(|| {
            FormatError::new(
                kind,
                w.len(),
                ErrorKind::Inconsistent {
                    what: "ctrl element image",
                },
            )
        })
    };
    let (a, b) = match version {
        CTRL_VERSION_FULL => (part(0..CTRL_ELEM_SIZE)?, &[][..]),
        CTRL_VERSION_JOBS16 => (part(0..88)?, part(152..CTRL_ELEM_SIZE)?),
        // the legacy layout: the version word is `set`, then offsets 4..396
        _ => (part(4..CTRL_ELEM_SIZE - 36)?, &[][..]),
    };
    w.u32(version);
    w.bytes(a);
    w.bytes(b);
    Ok(())
}

/// One object record: type word, base, extension.
pub fn write_record(
    w: &mut ByteWriter,
    r: &ObjRecord,
    kind: FormatKind,
) -> Result<(), FormatError> {
    w.u32(r.obj_type);
    write_base(w, &r.base);
    match &r.ext {
        ObjExt::None => {}
        ObjExt::Mover(m) => write_mover(w, m, kind)?,
        ObjExt::Ctrl { version, elem } => write_ctrl(w, *version, elem, kind)?,
    }
    Ok(())
}

/// A `.dyo`: the records, then the terminator word.
pub fn write_dyo(d: &DyoFile) -> Result<Vec<u8>, FormatError> {
    let mut w = ByteWriter::new();
    for r in &d.records {
        write_record(&mut w, r, FormatKind::Dyo)?;
    }
    w.u32(d.terminator);
    Ok(w.into_bytes())
}

/// Offset of the yaw (`m_fAngle`) inside a `.dyo` record: after the leading type word.
pub const DYO_ANGLE_AT: usize = 4;
/// Offset of the stored position (`x / 4, y, z / 4`) inside a `.dyo` record: after the type word, the yaw and
/// the axis.
pub const DYO_POS_AT: usize = 20;

/// The byte offset of each record of `d` in its file: every record has a fixed size for its type and on-disk
/// variant, so writing them one by one gives the offsets of the original.
pub fn dyo_record_offsets(d: &DyoFile) -> Result<Vec<usize>, FormatError> {
    let mut w = ByteWriter::new();
    let mut out = Vec::with_capacity(d.records.len());
    for r in &d.records {
        out.push(w.len());
        write_record(&mut w, r, FormatKind::Dyo)?;
    }
    Ok(out)
}

/// Offset of the scale inside an object record (`.dyo` or `.lnd`): after the type word, yaw, axis and position.
pub const REC_SCALE_AT: usize = 32;

/// The byte offset of each static object record of a `.lnd`, from the start of its object table
/// (`LandView::objects_offset`): the records have fixed sizes, so writing them gives the offsets.
pub fn lnd_object_offsets(
    objects: &[ObjRecord],
    table_at: usize,
) -> Result<Vec<usize>, FormatError> {
    let mut w = ByteWriter::new();
    let mut out = Vec::with_capacity(objects.len());
    for r in objects {
        out.push(table_at + w.len());
        write_record(&mut w, r, FormatKind::Lnd)?;
    }
    Ok(out)
}

/// A copy of `.dyo` bytes with the yaw and / or the stored position of the record at `offset` replaced
/// (`pos_stored`: x and z already divided by `OLD_MPU`). Every other byte stays, the name tails after a NUL too.
pub fn patch_dyo_placement(
    bytes: &[u8],
    offset: usize,
    angle: Option<f32>,
    pos_stored: Option<[f32; 3]>,
) -> Result<Vec<u8>, FormatError> {
    patch_record_placement(bytes, offset, angle, pos_stored, None)
}

/// A copy of `bytes` (a `.dyo` or `.lnd`) with the yaw, the stored position and / or the scale of the object
/// record at `offset` (its type word) replaced. Every other byte stays.
pub fn patch_record_placement(
    bytes: &[u8],
    offset: usize,
    angle: Option<f32>,
    pos_stored: Option<[f32; 3]>,
    scale: Option<[f32; 3]>,
) -> Result<Vec<u8>, FormatError> {
    let end = offset.saturating_add(REC_SCALE_AT + 12);
    if end > bytes.len() {
        return Err(FormatError::new(
            FormatKind::Dyo,
            offset,
            ErrorKind::UnexpectedEof {
                needed: (end - offset) as u64,
                remaining: bytes.len().saturating_sub(offset) as u64,
            },
        ));
    }
    let mut out = bytes.to_vec();
    let mut put = |at: usize, v: f32| {
        if let Some(dst) = out.get_mut(at..at + 4) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
    };
    if let Some(a) = angle {
        put(offset + DYO_ANGLE_AT, a);
    }
    if let Some(p) = pos_stored {
        for (k, v) in p.iter().enumerate() {
            put(offset + DYO_POS_AT + 4 * k, *v);
        }
    }
    if let Some(sc) = scale {
        for (k, v) in sc.iter().enumerate() {
            put(offset + REC_SCALE_AT + 4 * k, *v);
        }
    }
    Ok(out)
}

/// A `.lnd` in its own version's layout. The layers must be loaded ([`crate::lnd::LayerMode::Load`]).
pub fn write_lnd(l: &LandFile) -> Result<Vec<u8>, FormatError> {
    let k = FormatKind::Lnd;
    let bad = |field: &'static str, value: usize| {
        FormatError::new(
            k,
            0,
            ErrorKind::InvalidValue {
                field,
                value: value as i64,
            },
        )
    };
    if l.heights.len() != HEIGHT_COUNT {
        return Err(bad("heights", l.heights.len()));
    }
    if l.water.len() != PATCH_COUNT {
        return Err(bad("water patches", l.water.len()));
    }
    let Layers::Loaded(layers) = &l.layers else {
        return Err(bad("layers (skipped: parse with LayerMode::Load)", 0));
    };
    let mut w = ByteWriter::new();
    w.u32(l.version);
    if l.version >= 1 {
        let (x, z) = l
            .land_xz
            .ok_or_else(|| bad("land_xz missing for version", l.version as usize))?;
        w.i32(x);
        w.i32(z);
    }
    for h in &l.heights {
        w.f32(*h);
    }
    for p in &l.water {
        w.u8(p.height);
        w.u8(p.tex);
    }
    if l.version >= 2 {
        let loc = l
            .location
            .ok_or_else(|| bad("location map missing for version", l.version as usize))?;
        w.bytes(&loc);
    }
    let n = u8::try_from(layers.len()).map_err(|_| bad("layer count", layers.len()))?;
    w.u8(n);
    for layer in layers {
        if layer.patch_enable.len() != PATCH_COUNT || layer.light_map.len() != LIGHTMAP_TEXELS {
            return Err(bad("layer size", layer.light_map.len()));
        }
        w.u16(layer.texture_id);
        for v in &layer.patch_enable {
            w.i32(*v);
        }
        for v in &layer.light_map {
            w.u32(*v);
        }
    }
    let count = |n: usize| u32::try_from(n).map_err(|_| bad("record count", n));
    w.u32(count(l.objects.len())?);
    for r in &l.objects {
        write_record(&mut w, r, k)?;
    }
    if let Some(sfx) = &l.sfx {
        w.u32(count(sfx.len())?);
        for r in sfx {
            write_record(&mut w, r, k)?;
        }
    }
    Ok(w.into_bytes())
}
