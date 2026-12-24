//! In-memory handset and renderer. Only CPU buffers are addressable by the
//! plugin. The mock host copies them to the second image on explicit uploads.
use super::{
    Host, Pad,
    phoneswap::{LENS_H, LENS_TOP, LENS_W, LENS_X, Swap},
    tests::host,
};
use crate::body;
use std::cell::RefCell;

const START: usize = 0x1000_0000;
const BASE: usize = START - 0x0abb_e810;
const PHONE: usize = START + 0x100;
const ARCHETYPE: usize = START + 0x200;
const ALTERNATE: usize = 0xf16c_7bad_368c_5ade;
const HANDLER: usize = START + 0x300;
const MODEL: usize = START + 0x400;
const POOL: usize = START + 0x900;
const ATTACHED: usize = START + 0xa00;
const SCREEN: usize = START + 0xc00;
const HEADERS: usize = START + 0x1000;
const PANEL: usize = START + 0x1800;
const SHADERS: usize = START + 0x1850;
const VALUES: usize = START + 0x2080;
const NAMES: usize = VALUES - 0x730;
const DATA_START: usize = 0x2200;

#[derive(Default)]
struct Fixture {
    cpu: Vec<u8>,
    gpu: Vec<u8>,
    buffers: Vec<(usize, usize)>,
    writes: Vec<(usize, usize)>,
    checks: Vec<usize>,
    uploads: Vec<(usize, usize)>,
    supported: bool,
    fail_after: Option<usize>,
}

thread_local! {
    static DEVICE: RefCell<Fixture> = RefCell::new(Fixture::default());
}

fn word(bytes: &mut [u8], offset: usize, value: usize) {
    bytes[offset..][..4].copy_from_slice(&(value as u32).to_le_bytes());
}

// First vertex place and triangle per meshlet, using the phone's shares
// from the body tests. Supply valid counts even for the hidden trim.
fn triangles(shares: &[(usize, usize)], tris: usize, places: usize, n: usize) -> Vec<u8> {
    let mut bytes = vec![0; body::head(shares.len()) + 4 * tris + 2 * places];
    word(&mut bytes, 0, shares.len() | 0x8000_0000);
    word(&mut bytes, 4, tris);
    word(&mut bytes, 8, places);
    for (i, &(v, t)) in shares.iter().enumerate() {
        let (end_v, end_t) = shares.get(i + 1).copied().unwrap_or((places, tris));
        let size = (end_v - v - 1) | ((end_t - t - 1) << 7);
        word(&mut bytes, 12 + 16 * i, 0x3000_0000 | size);
        word(&mut bytes, 16 + 16 * i, v | (t << 16));
        for k in t..end_t {
            let corners = if k % 2 == 0 {
                (1 << 7) | (2 << 14)
            } else {
                1 | (3 << 7) | (2 << 14)
            };
            word(
                &mut bytes,
                body::head(shares.len()) + 4 * k,
                corners | (i << 21),
            );
        }
    }
    for (i, place) in bytes[body::head(shares.len()) + 4 * tris..]
        .chunks_exact_mut(2)
        .enumerate()
    {
        place.copy_from_slice(&((i % n) as u16).to_le_bytes());
    }
    bytes
}

#[derive(Clone, Copy)]
enum Shape {
    Original,
    Body,
    Glass,
    Screen,
}

// Stream starts are expressed as multiples of n after the 128-byte header.
// Mode 1 stores z,x,y. The live picture uses x,y,z in mode 2.
fn vertices(n: usize, shape: Shape) -> Vec<u8> {
    let body = matches!(shape, Shape::Body);
    let alternate = body || matches!(shape, Shape::Glass);
    let stride = if body {
        68
    } else if alternate {
        64
    } else {
        24
    };
    let mut bytes = vec![0; 0x80 + stride * n];
    word(&mut bytes, 0, 0x4042);
    // A blanket clear of any unused attribute must be visible to the test.
    bytes[0x80 + 8 * n..].fill(0xa5);
    let streams: &[(usize, usize, usize)] = if alternate {
        &[
            (1, 36, 0x26),
            (2, 8, 0x21),
            (3, 48, 0x28),
            (4, 52, 0x28),
            (6, 20, 0x26),
            (7, 24, 0x26),
            (8, 28, 0x25),
            (9, 32, 0x25),
            (11, 12, 0x27),
            (12, 40, 0x26),
            (13, 44, 0x26),
            (14, 56, if body { 0x42 } else { 0x28 }),
            (15, if body { 64 } else { 60 }, 0x28),
            (19, 16, 0x27),
        ]
    } else {
        &[(1, 8, 0x26), (2, 12, 0x21), (3, 16, 0x28), (4, 20, 0x28)]
    };
    for &(slot, multiple, kind) in streams {
        let offset = 0x80 + n * multiple;
        word(&mut bytes, 4 * slot, ((offset / 2) << 8) | kind);
    }
    let (lo, hi): ([f32; 3], [f32; 3]) = match shape {
        Shape::Original => ([-0.065, -0.03, -0.005], [0.065, 0.03, 0.005]),
        Shape::Body => (
            [-0.076477, -0.04383, -0.009907],
            [0.091292, 0.04383, 0.002026],
        ),
        Shape::Glass => (
            [-0.074127, -0.041478, -0.01006],
            [0.088942, 0.041478, -0.01006],
        ),
        Shape::Screen => ([-0.038086, -0.06787, 0.], [0.038086, 0.06787, 0.]),
    };
    for i in 0..3 {
        word(&mut bytes, 0x60 + 4 * i, lo[i].to_bits() as usize);
        let step = ((hi[i] - lo[i]) / 512.).max(1e-9);
        word(&mut bytes, 0x70 + 4 * i, step.to_bits() as usize);
    }
    word(
        &mut bytes,
        0x6c,
        if matches!(shape, Shape::Screen) { 2 } else { 1 },
    );
    for i in 0..n {
        // Either 0 or 512 along each axis. Hold the glass and screen flat.
        let depth = if hi[2] == lo[2] { 0 } else { (i & 4) << 23 };
        word(&mut bytes, 0x80 + i * 8, (i & 1) << 17);
        word(&mut bytes, 0x84 + i * 8, (i & 2) | depth);
    }
    bytes
}

impl Fixture {
    // First shader records from the two supported handsets. Only the
    // float4 at the named offset is writable in this simulated material.
    fn with_tint(six: bool) -> (Self, usize) {
        let mut d = Self::phone(true, six);
        let (material, offset) = if six {
            // Live six-part body. The loader has reused the original
            // parameter pointer, but the packed entries are still present.
            d.put(NAMES, 0x0800002100000401);
            d.put(NAMES + 8, 0x00000000c6f46e79);
            d.put(NAMES + 16, 0x000000041e77bf4c);
            d.put(NAMES + 0x38, 0x00400803a98e2243);
            d.put(NAMES + 0x40, 0x01001003f08653a5);
            d.put(NAMES + 0x48, 0x0040200348a892c5);
            // The real glass has a second identical descriptor.
            d.put(NAMES + 0x158, 0x01001003f08653a5);
            d.put(MODEL + 0x50, VALUES + 0xa8);
            (MODEL + 0x40, 16)
        } else {
            let names = VALUES - 0x450;
            d.put(names, 0x0800004400000701);
            d.put(names + 8, 0x00000000c8e8c282);
            d.put(names + 16, 0x00000004739e3d0d);
            d.put(names + 0xf8, 0x00c08003ff11711d);
            d.put(names + 0x100, 0x01009003f08653a5);
            d.put(names + 0x108, 0x0040a00348a892c5);
            d.put(MODEL + 0x90, VALUES + 0x158);
            (MODEL + 0x80, 144)
        };
        d.put(MODEL + 0x10, SHADERS);
        d.put(SHADERS, material);
        d.put(material + 8, VALUES);
        d.put(material + 0x20, 0x80000000);
        d.put(VALUES, VALUES + 8);
        let at = VALUES + 8 + offset;
        d.put(at, 0x3f8000003f800000);
        d.put(at + 8, 0x3f800000);
        d.gpu = d.cpu.clone();
        (d, at)
    }

    fn put(&mut self, at: usize, value: usize) {
        self.cpu[at - START..][..8].copy_from_slice(&value.to_le_bytes());
    }
    fn buffer(&mut self, header: usize, bytes: Vec<u8>) {
        let at = START + self.cpu.len().next_multiple_of(256);
        let words = bytes.len().div_ceil(4);
        self.cpu.resize(at - START + 4 * words, 0);
        self.cpu[at - START..][..bytes.len()].copy_from_slice(&bytes);
        self.buffers.push((at, bytes.len()));
        self.put(header + 8, words | (4 << 32) | (9 << 48));
        self.put(header + 0x18, at);
        self.put(header + 0x38, at + 0x5000_0000);
    }
    fn phone(supported: bool, alternate: bool) -> Self {
        let mut d = Self {
            cpu: vec![0; DATA_START],
            supported,
            ..Self::default()
        };
        d.put(PHONE + 0x28, HANDLER);
        d.put(HANDLER + 8, HANDLER + 0x40);
        d.put(HANDLER + 0x50, MODEL);
        if alternate {
            d.put(PHONE + 0x20, ARCHETYPE);
            d.put(ARCHETYPE + 0x60, ALTERNATE);
        }
        // Triangles, vertex places, actual vertex count.
        let parts: &[(usize, usize, usize)] = if alternate {
            &[
                (2240, 2385, 2326),
                (92, 81, 81),
                (1192, 1518, 1492),
                (52, 44, 44),
                (521, 791, 782),
                (42, 36, 36),
            ]
        } else {
            &[
                (1026, 991, 934),
                (208, 171, 171),
                (2, 4, 4),
                (328, 517, 512),
                (66, 74, 74),
                (2, 4, 4),
                (64, 101, 74),
                (2, 4, 4),
            ]
        };
        for (i, &(tris, places, n)) in parts.iter().enumerate() {
            let shares: &[(usize, usize)] = match (alternate, i) {
                (true, 0) => &[
                    (0, 0),
                    (121, 128),
                    (249, 242),
                    (361, 370),
                    (485, 498),
                    (611, 617),
                    (739, 731),
                    (866, 840),
                    (994, 953),
                    (1122, 1074),
                    (1237, 1202),
                    (1364, 1322),
                    (1492, 1434),
                    (1620, 1554),
                    (1748, 1653),
                    (1876, 1750),
                    (2002, 1866),
                    (2130, 1986),
                    (2244, 2114),
                    (2372, 2226),
                ],
                (true, 2) => &[
                    (0, 0),
                    (128, 124),
                    (256, 219),
                    (384, 322),
                    (511, 424),
                    (639, 517),
                    (766, 599),
                    (894, 708),
                    (1022, 823),
                    (1150, 911),
                    (1278, 998),
                    (1406, 1125),
                ],
                (true, 4) => &[
                    (0, 0),
                    (128, 104),
                    (256, 190),
                    (384, 267),
                    (512, 343),
                    (640, 423),
                    (767, 509),
                ],
                (false, 0) => &[
                    (0, 0),
                    (124, 128),
                    (245, 256),
                    (352, 384),
                    (480, 503),
                    (608, 619),
                    (736, 746),
                    (828, 874),
                    (956, 997),
                ],
                (false, 1) => &[(0, 0), (86, 104)],
                (false, 3) => &[(0, 0), (128, 100), (254, 185), (382, 261), (509, 324)],
                _ => &[(0, 0)],
            };
            let (base, shape) = if alternate {
                (
                    0x230,
                    if i % 2 == 0 {
                        Shape::Body
                    } else {
                        Shape::Glass
                    },
                )
            } else {
                (0x290, Shape::Original)
            };
            let part = MODEL + base + 0x40 * i;
            let header = HEADERS + 0x100 * i;
            d.put(part, header);
            d.put(part + 8, shares.len() | (tris << 16) | (places << 40));
            d.put(part + 0x28, header + 0x80);
            d.buffer(header, triangles(shares, tris, places, n));
            d.buffer(header + 0x80, vertices(n, shape));
        }
        // One live attached-pool entry with its own screen quad.
        d.put(START, POOL);
        d.put(POOL, ATTACHED);
        d.put(POOL + 8, 0x130 | (1 << 32));
        d.put(POOL + 0x28, POOL + 0x80);
        d.put(POOL + 0x30, 1);
        d.put(POOL + 0x80, 1);
        d.put(ATTACHED + 0x100, PHONE);
        d.put(ATTACHED + 0x28, SCREEN);
        d.put(SCREEN + 8, SCREEN + 0x40);
        d.put(SCREEN + 0x50, SCREEN + 0x80);
        let part = SCREEN + 0x80 + 0xe0;
        d.put(part + 8, 1 | (2 << 16) | (4 << 40));
        d.put(part + 0x28, PANEL);
        d.buffer(PANEL, vertices(4, Shape::Screen));
        d.gpu = d.cpu.clone();
        d
    }
}

extern "C" fn transfer(dst: usize, src: usize, len: usize) -> i32 {
    DEVICE.with_borrow_mut(|d| {
        if let Some(from) = d
            .cpu
            .get(src.wrapping_sub(START)..)
            .and_then(|v| v.get(..len))
        {
            // SAFETY: Host::read lends a writable output for this call.
            unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), dst as *mut u8, len) };
        } else if d.buffers.contains(&(dst, len))
            || (len == 16 && (dst == VALUES + 24 || dst == VALUES + 152))
        {
            // SAFETY: Host::write lends its source until this call returns.
            let from = unsafe { std::slice::from_raw_parts(src as *const u8, len) };
            d.cpu[dst - START..][..len].copy_from_slice(from);
            d.writes.push((dst, len));
        } else {
            return 0;
        }
        1
    })
}

extern "C" fn sync(base: usize, at: usize, len: usize, upload: i32) -> i32 {
    DEVICE.with_borrow_mut(|d| {
        if base != BASE || !d.buffers.contains(&(at, len)) {
            return 0;
        }
        if upload == 0 {
            d.checks.push(at);
        } else if upload == 1 && d.supported {
            if d.fail_after == Some(d.uploads.len()) {
                d.fail_after = None;
                return 0;
            }
            d.gpu[at - START..][..len].copy_from_slice(&d.cpu[at - START..][..len]);
            d.uploads.push((at, len));
        } else {
            return 0;
        }
        i32::from(d.supported)
    })
}

fn setup(supported: bool) -> (Host, Swap, Vec<u8>) {
    fixture(Fixture::phone(supported, false))
}

// Use the actual locally prepared display in both model layouts. No title
// data is embedded in the source or needed for ordinary unit tests.
fn expanded(alternate: bool) -> Option<Fixture> {
    let path = std::env::var_os("DG_SCREEN_PROFILE")?;
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 39344);
    let mut d = Fixture::phone(true, alternate);
    let part = SCREEN + 0x80 + 0xe0;
    // Keep clear of the eight handset parts and the screen VB header.
    let ib = HEADERS - 0x100;
    let desc = 0x10 + 0xa50;
    d.put(part, ib);
    d.put(
        part + 8,
        usize::from_le_bytes(bytes[desc + 8..][..8].try_into().unwrap()),
    );
    d.buffer(ib, bytes[0x7ce0..][..0x1ccc].to_vec());
    d.buffer(PANEL, bytes[0xbe0..][..0x7080].to_vec());
    d.gpu = d.cpu.clone();
    Some(d)
}

#[test]
fn lighting_tracks_only_successful_gain_changes_and_restores_the_phone() {
    use crate::windows::atlas::shade_for_gain;
    let Some(mut d) = expanded(true) else {
        return;
    };
    let gain = VALUES + 8 + 0x18;
    d.put(SCREEN + 0x80 + 0x48, VALUES);
    d.put(VALUES - 8, 0x004018035eebed48);
    d.put(VALUES, VALUES + 8);
    d.put(gain, 1f32.to_bits() as usize);
    d.gpu = d.cpu.clone();
    let (h, mut swap, orig) = fixture(d);
    swap.apply(&h, HANDLER, Pad::Plain).unwrap();
    assert!(swap.full_model());
    // The mock initially refuses the scalar write.
    swap.keep(&h, 28.);
    assert_eq!(shade_for_gain(swap.applied_glow()), 0);
    DEVICE.with_borrow_mut(|d| d.buffers.push((gain, 4)));
    swap.keep(&h, 28.);
    assert_eq!(shade_for_gain(swap.applied_glow()), 10);
    swap.keep(&h, 4.);
    assert_eq!(shade_for_gain(swap.applied_glow()), 4);
    swap.restore(&h);
    assert_eq!(swap.applied_glow(), 1.);
    DEVICE.with_borrow(|d| assert!(d.cpu == orig));
}

#[test]
fn full_model_round_trip_and_raised_controls() {
    use super::KEYS;
    use std::sync::atomic::Ordering::Relaxed;
    for alternate in [false, true] {
        let Some(d) = expanded(alternate) else {
            return;
        };
        let (vb, n) = *d.buffers.last().unwrap();
        let ib = d.buffers[d.buffers.len() - 2];
        let cut = vb - START..vb - START + n;
        let (h, mut swap, orig) = fixture(d);
        KEYS.store(0, Relaxed);
        swap.shell = 8;
        swap.apply(&h, HANDLER, Pad::Plain).unwrap();
        swap.light(&h, PHONE);
        assert!(swap.full_model() && swap.lit());
        for pad in Pad::ALL {
            swap.fit(&h, pad);
            let mesh = body::build(0, pad);
            let before = DEVICE.with_borrow(|d| {
                assert!(d.cpu == d.gpu);
                assert!(
                    d.writes.iter().all(|&(_, size)| size != 16),
                    "unexpected tint"
                );
                let buffer = &d.gpu[cut.clone()];
                let idle = &orig[cut.clone()];
                let uv0 =
                    (u32::from_le_bytes(buffer[12..16].try_into().unwrap()) >> 8) as usize * 2;
                let uv1 =
                    (u32::from_le_bytes(buffer[16..20].try_into().unwrap()) >> 8) as usize * 2;
                assert_eq!(buffer[uv1..], idle[uv1..]);
                let xyz = position(buffer, 0);
                let sx = if alternate { 0.98733 } else { 1. };
                let sz = if alternate { 0.98255 } else { 1. };
                for (i, v) in mesh.v.iter().enumerate() {
                    let a = position(buffer, i);
                    let [x, y, z] = v.p;
                    assert!((a[0] - xyz[0] - (x - mesh.v[0].p[0]) * sx).abs() < 1e-6);
                    assert!((a[1] - xyz[1] - (z - mesh.v[0].p[2]) * sz).abs() < 1e-6);
                    assert!((a[2] - xyz[2] + y - mesh.v[0].p[1]).abs() < 1e-6);
                    assert_eq!(
                        &buffer[uv0 + i * 4..][..4],
                        &body::pack_uv(crate::windows::atlas::uv(v.uv)).to_le_bytes()
                    );
                }
                if alternate
                    && pad == Pad::Shoulders
                    && let Some(dir) = std::env::var_os("DG_PREVIEW")
                {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::write(dir.join("mesh.vb"), buffer).unwrap();
                    std::fs::write(dir.join("mesh.ib"), &d.gpu[ib.0 - START..][..ib.1]).unwrap();
                    std::fs::write(dir.join("gold.rgba"), crate::windows::atlas::paint(8)).unwrap();
                }
                (buffer.to_vec(), d.uploads.len())
            });
            swap.shell = 0;
            swap.fit(&h, pad);
            DEVICE.with_borrow(|d| assert_eq!(d.uploads.len(), before.1));
            KEYS.store(crate::emu::A | crate::emu::RIGHT, Relaxed);
            swap.fit(&h, pad);
            DEVICE.with_borrow(|d| {
                assert_eq!(d.uploads.len(), before.1 + 1);
                assert!(d.gpu[cut.clone()] != before.0);
                assert!(d.cpu == d.gpu);
            });
            KEYS.store(0, Relaxed);
            swap.fit(&h, pad);
            DEVICE.with_borrow(|d| assert!(d.gpu[cut.clone()] == before.0));
        }
        swap.restore(&h);
        DEVICE.with_borrow(|d| assert!(d.cpu == orig && d.gpu == orig));
    }
}

#[test]
fn full_model_declines_mismatched_profiles_and_rolls_back_partial_uploads() {
    for failure in 0..=8 {
        let Some(mut d) = expanded(true) else {
            return;
        };
        if failure == 8 {
            let ib = d.buffers[d.buffers.len() - 2].0;
            d.cpu[ib - START + body::head(10)] ^= 1;
            d.gpu = d.cpu.clone();
        } else {
            d.fail_after = Some(failure);
        }
        let (h, mut swap, original) = fixture(d);
        assert!(swap.apply(&h, HANDLER, Pad::Plain).is_err());
        assert!(!swap.active());
        DEVICE.with_borrow(|d| {
            assert!(d.cpu == original && d.gpu == original);
            if failure == 8 {
                assert!(d.writes.is_empty());
            }
        });
    }
}

fn fixture(d: Fixture) -> (Host, Swap, Vec<u8>) {
    let original = d.cpu.clone();
    DEVICE.set(d);
    let mut swap = Swap::default();
    swap.phone = Some(PHONE);
    (
        Host {
            base: BASE,
            transfer,
            sync,
            ..host()
        },
        swap,
        original,
    )
}

// Read back the packed coordinates in storage order, independently of the
// swapper. Mode 1 stores z,x,y for the body and mode 2 x,up,out for the panel.
fn position(raw: &[u8], index: usize) -> [f32; 3] {
    let f = |at: usize| f32::from_le_bytes(raw[at..][..4].try_into().unwrap());
    let at = 0x80 + index * 8;
    let bits = u64::from_le_bytes(raw[at..][..8].try_into().unwrap());
    let values = [
        (bits >> 8) & 0xff_ffff,
        ((bits >> 24) & 0xff_ff00) | (bits & 255),
        bits >> 48,
    ];
    std::array::from_fn(|i| f(0x60 + 4 * i) + values[i] as f32 * f(0x70 + 4 * i))
}

const PLATE_OUT: f32 = 0.0026;

fn assert_plate(d: &Fixture, original: &[u8], glass_part: usize) {
    // These fixtures center the original glass and shell on the same x,z.
    // The first vertex of the replacement body's front ring gives its actual
    // depth. The live picture is measured outward from the *original* glass.
    let glass = d.buffers[2 * glass_part + 1].0 - START;
    let front = d.buffers[1].0 - START;
    let glass_y = position(&original[glass..], 0)[2];
    let front_y = position(&d.gpu[front..], 0)[2];
    let raw = &d.gpu[d.buffers.last().unwrap().0 - START..];
    assert_eq!(&raw[0x6c..0x70], &2u32.to_le_bytes());
    let corners = [0, 1, 2, 3].map(|i| position(raw, i));
    let near = |actual: f32, expected: f32| {
        assert!(
            (actual - expected).abs() < 0.00001,
            "expected {expected} m, got {actual} m"
        );
    };
    // Independently project the 6-part quad into the 4K reference. The old
    // test rectangle was 72 x 118 mm, the case filled 1175 x 1982 pixels.
    let screen_x = |x: f32| 1388. + (x + 0.036) * (2474. - 1388.) / 0.072;
    let screen_y = |z: f32| 96. + (0.063 - z) * (1879. - 96.) / 0.118;
    for (i, [x, z, out]) in corners.into_iter().enumerate() {
        near(front_y - (glass_y - out), PLATE_OUT);
        let (x, z) = if glass_part == 1 {
            (
                (screen_x(x) - 1932.5) * body::W / 1175.,
                (1079. - screen_y(z)) * body::L / 1982.,
            )
        } else {
            (x, z)
        };
        assert!(
            body::covers(x, z),
            "square corner outside the case at {x},{z}"
        );
        assert!((x - if i & 1 == 0 { -0.03675 } else { 0.03675 }).abs() < 0.00004);
        assert!((z - if i & 2 == 0 { -0.0561 } else { 0.0642 }).abs() < 0.00004);
    }
    if glass_part == 1 {
        use crate::{glass, windows::plate};
        let (x, y, w, h) = plate::rect(glass::LCD);
        let x_px = |col: usize| {
            screen_x(corners[0][0] + (corners[1][0] - corners[0][0]) * col as f32 / glass::W as f32)
        };
        let y_px = |row: usize| {
            screen_y(corners[2][1] + (corners[0][1] - corners[2][1]) * row as f32 / glass::H as f32)
        };
        for (actual, expected) in [
            (x_px(x), 1560.),
            (x_px(x + w), 2305.),
            (y_px(y), 211.),
            (y_px(y + h), 879.),
        ] {
            assert!(
                (actual - expected).abs() < 3.,
                "expected {expected}, got {actual}"
            );
        }
    }
    for row in [0, 2] {
        assert!(corners[row][0] < LENS_X - LENS_W / 2.);
        assert!(corners[row + 1][0] > LENS_X + LENS_W / 2.);
    }
    let top = body::L / 2. - LENS_TOP;
    assert!(body::PLATE_BOTTOM < top - LENS_H && body::PLATE_TOP > top);
}

#[test]
fn rounded_body_tint_is_scoped_changes_with_shell_and_restores() {
    for six in [true, false] {
        let (d, at) = Fixture::with_tint(six);
        let (h, mut swap, original) = fixture(d);
        swap.apply(&h, HANDLER, Pad::Plain).unwrap();
        swap.light(&h, PHONE);
        let offset = at - START;
        let read = || {
            DEVICE.with_borrow(|d| {
                let c =
                    |i: usize| f32::from_le_bytes(d.cpu[offset + 4 * i..][..4].try_into().unwrap());
                assert_eq!(
                    &d.cpu[VALUES - START..offset],
                    &original[VALUES - START..offset]
                );
                assert_eq!(
                    &d.cpu[offset + 16..DATA_START],
                    &original[offset + 16..DATA_START]
                );
                [c(0), c(1), c(2), c(3)]
            })
        };
        let [r, g, b, a] = read();
        assert!(b > r && r > g && g > 0. && a == 1.);
        swap.shell = 3;
        swap.fit(&h, Pad::Plain);
        let [r, g, b, a] = read();
        assert!(r == 0. && b > g && g > 0. && a == 1.);
        swap.restore(&h);
        DEVICE.with_borrow(|d| assert!(d.cpu == original && d.gpu == original));
    }
}

#[test]
fn shell_tint_skips_unrecognized_streamed_or_modified_materials() {
    for case in 0..4 {
        let (mut d, at) = Fixture::with_tint(true);
        if case == 0 {
            d.put(NAMES + 0x40, 0x01001403f08653a5);
        }
        if case == 1 {
            d.put(at, 0);
        }
        let (h, mut swap, mut expected) = fixture(d);
        swap.apply(&h, HANDLER, Pad::Plain).unwrap();
        if case < 2 {
            DEVICE.with_borrow(|d| assert!(!d.writes.contains(&(at, 16))));
        } else {
            DEVICE.with_borrow_mut(|d| {
                if case == 2 {
                    d.put(SHADERS, MODEL + 0x80);
                } else {
                    d.put(at, 1);
                }
                expected[0x1850..DATA_START].copy_from_slice(&d.cpu[0x1850..DATA_START]);
            });
        }
        swap.restore(&h);
        DEVICE.with_borrow(|d| assert!(d.cpu == expected));
    }
}

#[test]
fn body_tint_rejects_glass_and_invalid_material_ranges() {
    for six in [true, false] {
        for case in 0..8 {
            let (mut d, at) = Fixture::with_tint(six);
            let (body, names, record) = if six {
                (MODEL + 0x40, NAMES, NAMES + 0x40)
            } else {
                (MODEL + 0x80, VALUES - 0x450, VALUES - 0x350)
            };
            match case {
                0 => d.put(SHADERS, body + 0x40),
                1 => d.put(VALUES, VALUES + 16),
                2 => d.put(body + 0x10, VALUES + 0x98),
                3 => d.put(names, 0x0800002000000501),
                4 => d.put(names + 8, 0),
                5 => d.put(record - 8, 0),
                6 => d.put(record + 8, 0),
                _ => d.put(body + 8, 0x10000),
            }
            let original_gpu = d.gpu.clone();
            let (h, mut swap, original) = fixture(d);
            swap.apply(&h, HANDLER, Pad::Shoulders).unwrap();
            DEVICE.with_borrow(|d| assert!(!d.writes.contains(&(at, 16)), "case {case}"));
            swap.restore(&h);
            DEVICE.with_borrow(|d| assert!(d.cpu == original && d.gpu == original_gpu));
        }
    }
}

#[test]
fn split_buffers_upload_body_picture_button_changes_and_restoration() {
    let (h, mut swap, original) = setup(true);
    assert_eq!(swap.shared_buffers(&h, HANDLER), Ok(false));
    swap.apply(&h, HANDLER, Pad::ALL[0]).unwrap();
    assert!(swap.active() && !swap.lit());
    DEVICE.with_borrow(|d| {
        assert_eq!(
            d.uploads.len(),
            11,
            "eight vertex buffers and three body index buffers"
        );
        assert_eq!(d.writes, d.uploads);
        assert!(d.gpu == d.cpu && d.cpu != original);
    });
    swap.light(&h, PHONE);
    assert!(swap.lit());
    let plain = DEVICE.with_borrow(|d| {
        assert_eq!(d.uploads.len(), 12);
        assert_eq!(
            d.uploads.last(),
            d.buffers.last(),
            "the live picture is uploaded"
        );
        assert!(d.gpu == d.cpu);
        assert_plate(d, &original, 2);
        d.gpu.clone()
    });
    swap.fit(&h, Pad::ALL[1]);
    DEVICE.with_borrow(|d| {
        assert_eq!(
            d.uploads.len(),
            21,
            "hide buttons, upload vertices, redraw each LOD"
        );
        assert_eq!(d.writes, d.uploads);
        assert!(d.gpu == d.cpu && d.gpu != plain);
    });
    swap.restore(&h);
    assert!(!swap.active() && swap.phone.is_none());
    DEVICE.with_borrow(|d| {
        assert_eq!(d.uploads.len(), 33);
        assert_eq!(d.writes, d.uploads);
        assert!(
            d.cpu == original && d.gpu == original,
            "both images must match the original phone byte for byte"
        );
    });
}

#[test]
fn unsupported_split_buffers_are_rejected_before_any_write() {
    let (h, mut swap, original) = setup(false);
    assert!(swap.apply(&h, HANDLER, Pad::ALL[0]).is_err());
    assert!(!swap.active());
    DEVICE.with_borrow(|d| {
        assert!(!d.checks.is_empty());
        assert!(d.writes.is_empty() && d.uploads.is_empty());
        assert!(d.cpu == original && d.gpu == original);
    });
}

#[test]
fn failed_upload_reverts_the_current_cpu_edit_and_all_earlier_uploads() {
    let (h, mut swap, original) = setup(true);
    DEVICE.with_borrow_mut(|d| d.fail_after = Some(5));
    assert!(swap.apply(&h, HANDLER, Pad::ALL[0]).is_err());
    assert!(!swap.active());
    DEVICE.with_borrow(|d| {
        assert!(d.fail_after.is_none(), "the injected failure happened");
        assert_eq!(d.uploads.len(), 10, "five previous edits and five restores");
        assert!(
            d.cpu == original && d.gpu == original,
            "no partial mesh left on either side"
        );
    });
}

#[test]
fn restore_skips_reallocated_screen_even_when_its_payload_is_identical() {
    let (h, mut swap, mut expected) = setup(true);
    swap.apply(&h, HANDLER, Pad::ALL[0]).unwrap();
    swap.light(&h, PHONE);
    assert!(swap.lit());
    let panel = DEVICE.with_borrow_mut(|d| {
        let (at, len) = *d.buffers.last().unwrap();
        let range = at - START..at - START + len;
        assert!(expected[range.clone()] != d.cpu[range.clone()]);
        expected[range.clone()].copy_from_slice(&d.cpu[range]);
        // Simulate a new resource that reuses the CPU address and old bytes.
        d.put(PANEL + 0x38, 0x7000_0000);
        (at, len)
    });
    swap.restore(&h);
    DEVICE.with_borrow(|d| {
        assert_eq!(d.uploads.iter().filter(|&&b| b == panel).count(), 1);
        assert_eq!(d.writes, d.uploads);
        assert!(d.gpu == expected, "all other resources were restored");
        let header = PANEL + 0x38 - START;
        expected[header..][..8].copy_from_slice(&0x7000_0000usize.to_le_bytes());
        assert!(
            d.cpu == expected,
            "the replacement allocation was left alone"
        );
    });
}

#[test]
fn undersized_final_lod_buffer_stops_the_whole_swap_before_writes() {
    let (h, mut swap, _) = setup(true);
    DEVICE.with_borrow_mut(|d| d.put(HEADERS + 0x780 + 8, 1 | (4 << 32) | (9 << 48)));
    assert!(swap.apply(&h, HANDLER, Pad::ALL[0]).is_err());
    assert!(!swap.active());
    DEVICE.with_borrow(|d| {
        assert!(!d.checks.is_empty());
        assert!(d.writes.is_empty() && d.uploads.is_empty());
    });
}

#[test]
fn shared_memory_round_trip_needs_no_upload_api() {
    let (h, mut swap, _) = setup(false);
    let original = DEVICE.with_borrow_mut(|d| {
        for i in 0..d.buffers.len() {
            d.put(HEADERS + 0x80 * i + 0x38, d.buffers[i].0);
        }
        d.cpu.clone()
    });
    assert_eq!(swap.shared_buffers(&h, HANDLER), Ok(true));
    swap.apply(&h, HANDLER, Pad::ALL[0]).unwrap();
    swap.light(&h, PHONE);
    assert!(swap.lit());
    swap.fit(&h, Pad::ALL[1]);
    swap.restore(&h);
    DEVICE.with_borrow(|d| {
        assert_eq!(d.writes.len(), 33);
        assert!(d.cpu == original);
        assert!(d.checks.is_empty() && d.uploads.is_empty());
    });
}

#[test]
fn six_part_phone_swaps_all_three_levels_and_cycles_every_pad() {
    let (h, mut swap, original) = fixture(Fixture::phone(true, true));
    assert_eq!(swap.shared_buffers(&h, HANDLER), Ok(false));
    swap.apply(&h, HANDLER, Pad::Plain).unwrap();
    assert!(swap.active() && !swap.lit());
    swap.light(&h, PHONE);
    assert!(swap.lit());
    let plain = DEVICE.with_borrow(|d| {
        // Each LOD has a body index buffer, a body vertex buffer, and glass.
        // The live quad is the last buffer. Glass index buffers stay intact.
        let expected = [0, 1, 3, 4, 5, 7, 8, 9, 11, 12].map(|i| d.buffers[i]);
        assert_eq!(d.uploads, expected);
        assert_eq!(d.writes, d.uploads);
        assert!(d.cpu == d.gpu);
        for (at, len) in expected {
            let r = at - START..at - START + len;
            assert!(d.cpu[r.clone()] != original[r], "buffer {at:#x} unchanged");
        }
        assert_plate(d, &original, 1);
        d.gpu.clone()
    });
    let mut expected = 10;
    let mut shoulders = false;
    for pad in Pad::ALL.into_iter().skip(1).chain([Pad::Plain]) {
        swap.fit(&h, pad);
        DEVICE.with_borrow(|d| {
            let changes = [0, 1, 0, 4, 5, 4, 8, 9, 8].map(|i| d.buffers[i]);
            if shoulders != pad.shoulders() {
                assert_eq!(&d.uploads[expected..], &changes, "pad {pad:?}");
                expected += changes.len();
                shoulders = pad.shoulders();
            }
            assert_eq!(d.uploads.len(), expected);
            assert_eq!(d.writes, d.uploads);
            assert!(d.gpu == d.cpu);
            assert_eq!(d.gpu == plain, !pad.shoulders());
        });
    }
    swap.restore(&h);
    assert!(!swap.active() && swap.phone.is_none());
    DEVICE.with_borrow(|d| {
        assert_eq!(d.uploads.len(), 10 + 9 * 2 + 10);
        assert_eq!(d.writes, d.uploads);
        assert!(d.cpu == original && d.gpu == original);
    });
}

fn assert_body(raw: &[u8], old: &[u8], lod: usize, pad: Pad, shell_id: u32) {
    let n = crate::phoneswap::vb_count(old).unwrap();
    let detail = if matches!(n, 2326 | 1492 | 782) {
        0
    } else {
        lod
    };
    let (mesh, end) = body::in_hand(detail, pad);
    assert!(end > 0 && end <= mesh.v.len() && mesh.v.len() <= n);
    let stream = |slot: usize| {
        let desc = u32::from_le_bytes(old[4 * slot..][..4].try_into().unwrap());
        if slot == 3 || slot == 4 {
            assert_eq!(desc & 255, 0x28);
        }
        let start = 2 * (desc >> 8) as usize;
        start..start + 4 * n
    };
    // Position box, packed positions, colour, frame and UVs are the only
    // mutable ranges. The six-part model interleaves many other attributes.
    let mut expected = old.to_vec();
    for range in [
        0x60..0x80 + 8 * n,
        stream(1),
        stream(2),
        stream(3),
        stream(4),
    ] {
        expected[range.clone()].copy_from_slice(&raw[range]);
    }
    assert!(
        raw == expected.as_slice(),
        "unrelated stream changed on LOD {lod} {pad:?}"
    );
    let (plastic, keys) = raw[stream(1)][..mesh.v.len() * 4].split_at(end * 4);
    let [r, g, b] = crate::art::colour(shell_id);
    assert!(plastic.chunks_exact(4).all(|p| p == [r, g, b, 255]));
    assert!(keys.iter().all(|v| *v == 255), "key tint on LOD {lod}");
    let uv = &raw[stream(3)][..mesh.v.len() * 4];
    assert!(
        uv == &raw[stream(4)][..uv.len()],
        "different UV channels on LOD {lod} {pad:?}"
    );
    let (shell, controls) = uv.split_at(end * 4);
    assert_ne!(&shell[..4], &[0xa5; 4], "unchanged donor UVs");
    assert!(shell.chunks_exact(4).all(|p| p == &shell[..4]));
    if !controls.is_empty() {
        assert_ne!(&controls[..4], &[0xa5; 4], "unchanged donor UVs");
        assert_ne!(&controls[..4], &shell[..4], "same texel for shell and keys");
        assert!(controls.chunks_exact(4).all(|p| p == &controls[..4]));
    }
    // The attached face draws the original keys. No second copy can
    // poke through, including under a change of console or distance.
    let front_y = position(raw, 0)[2];
    for i in end..mesh.v.len() {
        assert!(
            position(raw, i)[2] >= front_y,
            "{pad:?} LOD {lod} duplicate key"
        );
    }
    if detail == 0 {
        assert!(mesh.v.len() >= end + 4, "cartridge missing");
        assert_eq!(mesh.v.len() > end + 4, pad.shoulders());
    }
}

#[test]
fn only_the_cartridge_and_shoulders_use_the_donor_trim() {
    for alternate in [false, true] {
        let (h, mut swap, original) = fixture(Fixture::phone(true, alternate));
        swap.apply(&h, HANDLER, Pad::Plain).unwrap();
        swap.light(&h, PHONE);
        assert!(swap.lit());
        let before = DEVICE.with_borrow(|d| d.gpu.clone());
        for pad in Pad::ALL {
            swap.fit(&h, pad);
            DEVICE.with_borrow(|d| {
                assert!(d.gpu == d.cpu);
                assert_plate(d, &original, if alternate { 1 } else { 2 });
                let body_buffers = if alternate { [1, 5, 9] } else { [1, 7, 13] };
                for (lod, index) in body_buffers.into_iter().enumerate() {
                    let (vb, len) = d.buffers[index];
                    let range = vb - START..vb - START + len;
                    assert_body(&d.gpu[range.clone()], &original[range], lod, pad, 0);
                }
            });
        }
        swap.fit(&h, Pad::Plain);
        DEVICE.with_borrow(|d| assert!(d.gpu == before && d.cpu == before));
        swap.restore(&h);
        DEVICE.with_borrow(|d| assert!(d.gpu == original && d.cpu == original));
    }
}

#[test]
fn shell_change_updates_only_body_vertices_then_restores() {
    for alternate in [false, true] {
        let (h, mut swap, original) = fixture(Fixture::phone(true, alternate));
        swap.apply(&h, HANDLER, Pad::Plain).unwrap();
        swap.light(&h, PHONE);
        let before = DEVICE.with_borrow(|d| (d.gpu.clone(), d.uploads.len()));
        swap.shell = 3;
        swap.fit(&h, Pad::Plain);
        swap.fit(&h, Pad::Plain);
        DEVICE.with_borrow(|d| {
            let ids = if alternate { [1, 5, 9] } else { [1, 7, 13] };
            assert_eq!(&d.uploads[before.1..], &ids.map(|i| d.buffers[i]));
            assert!(d.cpu == d.gpu);
            for (lod, i) in ids.into_iter().enumerate() {
                let (vb, len) = d.buffers[i];
                let range = vb - START..vb - START + len;
                assert_body(&d.gpu[range.clone()], &original[range], lod, Pad::Plain, 3);
            }
        });
        swap.shell = 0;
        swap.fit(&h, Pad::Plain);
        DEVICE.with_borrow(|d| assert!(d.cpu == before.0 && d.gpu == before.0));
        swap.restore(&h);
        DEVICE.with_borrow(|d| assert!(d.gpu == original && d.cpu == original));
    }
}

#[test]
fn six_part_phone_rejects_mixed_or_changed_parts_before_writing() {
    for (i, counts) in [
        (0, 9 | (1026 << 16) | (991 << 40)), // original phone's near body
        (3, 1 | (2 << 16) | (4 << 40)),      // original phone's glass
        (5, 1 | (42 << 16) | (37 << 40)),    // last part changed by one place
    ] {
        let (h, mut swap, _) = fixture(Fixture::phone(true, true));
        assert_eq!(swap.shared_buffers(&h, HANDLER), Ok(false));
        DEVICE.with_borrow_mut(|d| d.put(MODEL + 0x230 + 0x40 * i + 8, counts));
        assert!(swap.shared_buffers(&h, HANDLER).is_err(), "part {i}");
        assert!(swap.apply(&h, HANDLER, Pad::Plain).is_err(), "part {i}");
        assert!(!swap.active());
        DEVICE.with_borrow(|d| assert!(d.writes.is_empty() && d.uploads.is_empty()));
    }
}
