//! Two-slot persisted state in the upper flash sectors.
//!
//! The image ends well below these sectors, and programming a slot always
//! leaves the other one intact, so a power cut during a save cannot lose the
//! last good state.

use teensy4_bsp::ral::flexspi;

use crate::runtime::{SLOT_SIZE, StateStore};

const FLASH_BASE: usize = 0x6000_0000;
/// Last two sectors of the 2 MiB flash region.
const SLOT_OFFSET: [u32; 2] = [0x001E_E000, 0x001E_F000];
const PAGE: usize = 128;

#[derive(Debug)]
pub struct FlashStateStore;

impl StateStore for FlashStateStore {
    fn read(&self, slot: u8, out: &mut [u8]) -> Option<usize> {
        let offset = *SLOT_OFFSET.get(slot as usize)?;
        let len = out.len().min(SLOT_SIZE);
        unsafe {
            core::ptr::copy_nonoverlapping(
                (FLASH_BASE + offset as usize) as *const u8,
                out.as_mut_ptr(),
                len,
            );
        }
        Some(len)
    }

    fn write(&self, slot: u8, data: &[u8]) -> bool {
        let Some(&offset) = SLOT_OFFSET.get(slot as usize) else {
            return false;
        };
        if data.len() > SLOT_SIZE {
            return false;
        }
        cortex_m::interrupt::free(|_| unsafe { program_slot(offset, data) })
    }
}

fn sectors() -> &'static flexspi::RegisterBlock {
    unsafe { &*flexspi::FLEXSPI1 }
}

fn wait_idle(sectors: &flexspi::RegisterBlock) -> bool {
    for _ in 0..1_000_000 {
        if sectors.STS0.read() & (1 << 1) != 0 {
            return true;
        }
    }
    false
}

fn finish(sectors: &flexspi::RegisterBlock) -> bool {
    for _ in 0..1_000_000 {
        let interrupt = sectors.INTR.read();
        if interrupt & 1 != 0 {
            sectors.INTR.write(interrupt);
            return interrupt & (1 << 3) == 0;
        }
    }
    false
}

/// Issues one IP command from the configuration block's lookup table.
fn command(
    sectors: &flexspi::RegisterBlock,
    sequence: u8,
    address: u32,
    data: Option<&[u8]>,
) -> bool {
    if !wait_idle(sectors) {
        return false;
    }
    sectors.INTR.write(0xF);
    sectors.IPCR0.write(address);
    let length = data.map_or(0, |data| data.len() as u32);
    sectors.IPCR1.write(((sequence as u32) << 16) | length);
    if let Some(data) = data {
        sectors.IPTXFCR.write(1);
        for (index, chunk) in data.chunks(4).enumerate() {
            let mut word = [0xFFu8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sectors.TFDR[index].write(u32::from_le_bytes(word));
        }
    }
    sectors.IPCMD.write(1);
    finish(sectors)
}

fn status(sectors: &flexspi::RegisterBlock) -> u8 {
    sectors.IPRXFCR.write(1);
    if !command(sectors, 1, 0, None) {
        return 0xFF;
    }
    (sectors.RFDR[0].read() & 0xFF) as u8
}

fn wait_ready(sectors: &flexspi::RegisterBlock) {
    for _ in 0..1_000_000 {
        if status(sectors) & 1 == 0 {
            return;
        }
    }
}

unsafe fn program_slot(offset: u32, data: &[u8]) -> bool {
    let sectors = sectors();
    // Sequence 3 is write enable, 5 sector erase, 9 page program.
    if !command(sectors, 3, 0, None) || !command(sectors, 5, offset, None) {
        return false;
    }
    wait_ready(sectors);
    for (index, chunk) in data.chunks(PAGE).enumerate() {
        let address = offset + (index * PAGE) as u32;
        if !command(sectors, 3, 0, None) || !command(sectors, 9, address, Some(chunk)) {
            return false;
        }
        wait_ready(sectors);
    }
    true
}
