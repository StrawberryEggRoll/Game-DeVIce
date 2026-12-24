//! No game or host DLL. Only the mock address range below is readable.
use super::{Host, World, phoneswap};
use std::cell::RefCell;

const START: usize = 0x1000_0000;
const PHONE: usize = START + 0x100;
const HANDLER: usize = START + 0x200;
const SHAPE: usize = START + 0x400;
const BUFFERS: usize = START + 0x1000;
const SCREEN: usize = START + 0x2000;
const PANEL: usize = START + 0x2200;
const STORAGE: usize = START + 0x2400;
const POOL: usize = START + 0x2600;

thread_local! {
    static BYTES: RefCell<[u8; 0x3000]> = const { RefCell::new([0; 0x3000]) };
}

fn put(at: usize, value: usize) {
    BYTES.with_borrow_mut(|b| b[at - START..][..8].copy_from_slice(&value.to_le_bytes()));
}

extern "C" fn read(dst: usize, src: usize, len: usize) -> i32 {
    BYTES.with_borrow(|b| {
        let Some(src) = b.get(src.wrapping_sub(START)..).and_then(|b| b.get(..len)) else {
            return 0;
        };
        // SAFETY: Host::read lends a writable output slice for this synchronous call.
        unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), dst as *mut u8, len) };
        1
    })
}

pub(super) fn host() -> Host {
    extern "C" fn invoke(_: usize, _: u64, _: *const u64, _: usize, _: *mut u64, _: usize) -> i32 {
        0
    }
    extern "C" fn game_call(_: usize, _: *const u64, _: usize, _: *mut u64) -> i32 {
        0
    }
    extern "C" fn pose(_: extern "C" fn(usize), _: usize) -> i32 {
        0
    }
    extern "C" fn log(_: usize, _: i32, _: *const u8, _: usize) {}
    extern "C" fn hook(_: usize, _: usize, _: *const u8, _: usize, _: usize, _: *mut usize) -> u64 {
        0
    }
    extern "C" fn unhook(_: usize, _: u64) -> i32 {
        0
    }
    extern "C" fn sync(_: usize, _: usize, _: usize, _: i32) -> i32 {
        0
    }
    Host {
        api: 0,
        base: START - 0x0ABB_E810,
        size: 184995840,
        invoke,
        transfer: read,
        game_call,
        pose,
        log,
        hook,
        unhook,
        sync,
    }
}

#[test]
fn shared_buffers_checks_each_lod_and_the_attached_screen() {
    let h = host();
    let mut phone = phoneswap::Swap::default();
    phone.phone = Some(PHONE);
    let check = || phone.shared_buffers(&h, HANDLER);
    let counts = [
        (9, 1026, 991),
        (2, 208, 171),
        (1, 2, 4),
        (5, 328, 517),
        (1, 66, 74),
        (1, 2, 4),
        (1, 64, 101),
        (1, 2, 4),
    ];
    put(HANDLER + 8, HANDLER + 0x40);
    put(HANDLER + 0x50, SHAPE);
    let mut buffers = vec![PANEL];
    for (i, (meshlets, tris, places)) in counts.into_iter().enumerate() {
        let part = SHAPE + 0x290 + i * 0x40;
        let vertices = BUFFERS + i * 0x100;
        put(part + 8, meshlets | (tris << 16) | (places << 40));
        put(part + 0x28, vertices);
        buffers.push(vertices);
        if matches!(i, 0 | 3 | 6) {
            put(part, vertices + 0x40);
            buffers.push(vertices + 0x40);
        }
    }
    for &b in &buffers {
        put(b + 0x18, b + 0x8000);
        put(b + 0x38, b + 0x8000);
    }
    assert!(check().unwrap_err().contains("screen pool"));
    // One active slot, attached to this handset, containing a single quad.
    put(START, POOL);
    put(POOL, STORAGE);
    put(POOL + 8, 0x130 | (1 << 32));
    put(POOL + 0x28, POOL + 0x80);
    put(POOL + 0x30, 1);
    put(POOL + 0x80, 1);
    put(STORAGE + 0x100, PHONE);
    put(STORAGE + 0x28, SCREEN);
    put(SCREEN + 8, SCREEN + 0x40);
    put(SCREEN + 0x50, SCREEN + 0x80);
    put(SCREEN + 0x80 + 0xE0 + 8, 1 | (2 << 16) | (4 << 40));
    put(SCREEN + 0x80 + 0xE0 + 0x28, PANEL);
    assert_eq!(check(), Ok(true));
    // Inactive slots beyond the readable region must not hide a valid attachment.
    put(POOL + 8, 0x130 | (16 << 32));
    assert_eq!(check(), Ok(true));
    put(BUFFERS + 0x38, 0x6000_0000);
    put(PANEL + 0x38, 0);
    assert!(check().unwrap_err().contains("screen allocation"));
    put(PANEL + 0x38, PANEL + 0x8000);
    put(BUFFERS + 0x38, BUFFERS + 0x8000);
    for b in buffers {
        put(b + 0x38, 0x6000_0000); // deliberately outside the readable fixture
        assert_eq!(check(), Ok(false), "separate GPU address at {b:#x}");
        put(b + 0x38, b + 0x8000);
    }
    assert_eq!(check(), Ok(true));
    put(SHAPE + 0x290 + 8, 0);
    assert!(check().unwrap_err().contains("part 0"));
}

#[test]
fn camera_and_grip_tick_while_model_streams_and_retries_back_off() {
    const PED: [u64; 2] = [3, 4];
    const HELD: [u64; 2] = [5, 6];
    #[derive(Default)]
    struct Calls {
        model: usize,
        grip_offsets: usize,
        camera_attaches: usize,
        camera_destroys: usize,
        logs: Vec<String>,
    }
    thread_local! {
        static CALLS: RefCell<Calls> = RefCell::new(Calls::default());
    }
    extern "C" fn log(_: usize, _: i32, line: *const u8, len: usize) {
        // SAFETY: Host::log keeps the UTF-8 line live until this call returns.
        let bytes = unsafe { std::slice::from_raw_parts(line, len) };
        CALLS.with_borrow_mut(|c| c.logs.push(String::from_utf8_lossy(bytes).into_owned()));
    }
    extern "C" fn invoke(
        _: usize,
        hash: u64,
        args: *const u64,
        n: usize,
        out: *mut u64,
        len: usize,
    ) -> i32 {
        // SAFETY: Host::call provides valid input and output slices for this call.
        let args = unsafe { std::slice::from_raw_parts(args, n) };
        let out = unsafe { std::slice::from_raw_parts_mut(out, len) };
        CALLS.with_borrow_mut(|c| {
            match hash {
                0x6471_F11F_F69D_8A77 if len == 2 => out.copy_from_slice(&PED),
                0x6DEF_2C9A_2589_560C => {
                    c.model += 1;
                    // The model native becomes available but the object pool stays empty.
                    if c.model == 1 {
                        return 0;
                    }
                    out[0] = 0x1234;
                }
                0x4F1E_D7B7_E766_0CD7 if args.starts_with(&PED) => c.grip_offsets += 1,
                0xD81D_29F4_6746_6460 | 0x89B0_28FB_EAC5_2BA8 => out[0] = 1,
                0x904F_5A6D_023F_2080 if args.get(1..3) == Some(&HELD[..]) => {
                    c.camera_attaches += 1
                }
                0x2802_AEBA_B198_1F49 => c.camera_destroys += 1,
                _ => {}
            }
            1
        })
    }
    let h = Host {
        invoke,
        log,
        ..host()
    };
    let mut world = World::default();
    for _ in 0..301 {
        world.tick(h, HELD);
    }
    assert!(world.camera.is_on());
    assert!(!world.swap.active());
    world.reset();
    assert!(!world.camera.is_on());
    CALLS.with_borrow(|c| {
        assert_eq!(c.model, 32, "retry at 1, 9, ..., 233, 241, 301");
        assert_eq!(c.grip_offsets, 4 * 301);
        assert_eq!(c.camera_attaches, 301);
        assert_eq!(c.camera_destroys, 1);
        assert!(c.logs.iter().all(|s| s.starts_with("[GameDevice] ")));
        for stage in [
            "verified handset",
            "GET_ENTITY_MODEL",
            "object-pool",
            "retrying less often",
        ] {
            assert_eq!(
                c.logs.iter().filter(|s| s.contains(stage)).count(),
                1,
                "{stage}"
            );
        }
    });
}
