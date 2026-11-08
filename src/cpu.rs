mod addressing;
mod instruction_set;

use crate::bus::Bus;

const CARRY: u8 = 1 << 0;
const ZERO: u8 = 1 << 1;
const INTERRUPT_DISABLE: u8 = 1 << 2;
const DECIMAL: u8 = 1 << 3;
const BREAK: u8 = 1 << 4;
const UNUSED: u8 = 1 << 5;
const OVERFLOW: u8 = 1 << 6;
const NEGATIVE: u8 = 1 << 7;

/// The Ricoh 2A03 CPU used by the NES: a 6502 core without decimal mode.
pub struct Cpu {
    /// Accumulator: the main register for arithmetic and logic.
    a: u8,
    /// Index register X.
    x: u8,
    /// Index register Y.
    y: u8,
    /// Stack pointer: the low byte of the next free stack slot at
    /// `0x0100 + sp`. The stack grows downward.
    sp: u8,
    /// Status flags (`N V - B D I Z C`, bit 7 to bit 0). Bit 4 is
    /// never stored and bit 5 is always 1.
    status: u8,
    /// Program counter: the address of the next byte to fetch.
    pc: u16,
}

impl Cpu {
    /// Creates a CPU in its power-on state.
    pub fn new() -> Self {
        Self {
            a: 0,
            x: 0,
            y: 0,
            sp: 0xFD,
            status: 0x24,
            pc: 0,
        }
    }

    /// Puts the CPU in its post-reset state.
    ///
    /// Loads `pc` from the RESET vector at `0xFFFC`, subtracts 3 from `sp`
    /// (wrapping) without writing to the stack, and sets INTERRUPT_DISABLE.
    /// `a`, `x`, `y` and the other flags are unchanged.
    pub fn reset(&mut self, bus: &mut impl Bus) {
        self.pc = read_u16(bus, 0xFFFC);

        // Hardware runs the interrupt sequence with stack writes suppressed,
        // so only `sp` moves.
        self.dec_sp(3);

        self.set_flag(INTERRUPT_DISABLE, true);
    }

    /// Fetches the next byte at `pc` and decodes it into an opcode,
    /// then resolves the addressing mode for the instruction, before
    /// executing the instruction. Returns the CPU cycles it took.
    ///
    /// Panics if the opcode byte cannot be decoded.
    fn step(&mut self, bus: &mut impl Bus) -> u8 {
        let opcode_address = self.pc;
        let opcode_byte = self.fetch(bus);

        let opcode = instruction_set::decode(opcode_byte).expect(&format!(
            "unimplemented opcode 0x{:X} at 0x{:X}",
            opcode_byte, opcode_address,
        ));

        let (address, page_crossed) = match opcode.mode {
            addressing::AddressingMode::Implied | addressing::AddressingMode::Accumulator => {
                (0, false)
            }
            _ => self.resolve_address(bus, opcode.mode),
        };

        match opcode.mnemonic {
            instruction_set::Mnemonic::Lda => {
                self.lda(bus, address);
            }
            instruction_set::Mnemonic::Nop => {
                // No-op
            }
        }

        if opcode.page_penalty && page_crossed {
            opcode.cycles + 1
        } else {
            opcode.cycles
        }
    }

    /// Adds `value` to `sp`, wrapping on overflow.
    fn inc_sp(&mut self, value: u8) {
        self.sp = self.sp.wrapping_add(value);
    }

    /// Subtracts `value` from `sp`, wrapping on underflow.
    fn dec_sp(&mut self, value: u8) {
        self.sp = self.sp.wrapping_sub(value);
    }

    /// Returns `true` if the status bit selected by `flag` is set.
    ///
    /// `flag` must be a single-bit mask such as `CARRY` or `ZERO`.
    fn get_flag(&self, flag: u8) -> bool {
        self.status & flag != 0
    }

    /// Sets the status bit selected by `flag` to `value`, leaving the other
    /// bits unchanged.
    fn set_flag(&mut self, flag: u8, value: bool) {
        let bit_value = if value { flag } else { 0 };
        self.status = self.status & !flag | bit_value;
    }

    /// Sets ZERO if `result` is 0 and NEGATIVE if bit 7 of `result` is set,
    /// clearing them otherwise. Other flags are unchanged.
    fn update_zero_and_negative(&mut self, result: u8) {
        self.set_flag(ZERO, result == 0);
        self.set_flag(NEGATIVE, (result >> 7) == 1);
    }

    /// Writes `value` to `0x0100 + sp`, then decrements `sp`, wrapping from
    /// `0x00` to `0xFF` so the stack stays in page 1.
    fn push(&mut self, bus: &mut impl Bus, value: u8) {
        bus.write(0x0100 + self.sp as u16, value);
        self.dec_sp(1);
    }

    /// Increments `sp` (wrapping from `0xFF` to `0x00`), then returns the byte
    /// at `0x0100 + sp`. The reverse of [`Cpu::push`].
    fn pull(&mut self, bus: &mut impl Bus) -> u8 {
        self.inc_sp(1);
        bus.read(0x0100 + self.sp as u16)
    }

    /// Pushes `value` high byte first, so a later [`Cpu::pull`] returns the
    /// low byte first.
    fn push_u16(&mut self, bus: &mut impl Bus, value: u16) {
        self.push(bus, (value >> 8) as u8);
        self.push(bus, value as u8);
    }

    /// Pulls a `u16` off the stack, low byte first. The reverse of
    /// [`Cpu::push_u16`].
    fn pull_u16(&mut self, bus: &mut impl Bus) -> u16 {
        let low = self.pull(bus);
        let high = self.pull(bus);
        bytes_to_address(high, low)
    }

    /// Returns the byte at `pc` and advances `pc`, wrapping from `0xFFFF` to
    /// `0x0000`.
    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let byte = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        byte
    }
}

/// Returns an unsigned 16-bit address given by `high` and `low` bytes.
fn bytes_to_address(high: u8, low: u8) -> u16 {
    let high_u16 = high as u16;
    let low_u16 = low as u16;
    high_u16 << 8 | low_u16
}

/// Reads a little-endian `u16` from `address` and `address + 1`, wrapping
/// from `0xFFFF` to `0x0000`.
fn read_u16(bus: &mut impl Bus, address: u16) -> u16 {
    let high_index = if address == 0xFFFF {
        0x0000
    } else {
        address + 1
    };
    let low = bus.read(address);
    let high = bus.read(high_index);

    bytes_to_address(high, low)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Maximum available RAM, 64 KB
    const AVAILABLE_MEMORY: usize = 65536;

    pub(super) struct MockBus {
        memory: [u8; AVAILABLE_MEMORY],
    }

    impl MockBus {
        pub(super) fn new() -> Self {
            Self {
                memory: [0; AVAILABLE_MEMORY],
            }
        }
    }

    impl Bus for MockBus {
        fn read(&mut self, address: u16) -> u8 {
            // TODO: Simulate hardware side-effects:
            // - 0x2002 address clears vblank
            // - 0x4016 shifts controller state
            self.memory[address as usize]
        }

        fn write(&mut self, address: u16, value: u8) {
            self.memory[address as usize] = value;
        }
    }

    #[test]
    fn new_sets_power_on_state() {
        let cpu = Cpu::new();

        assert_eq!(cpu.a, 0);
        assert_eq!(cpu.x, 0);
        assert_eq!(cpu.y, 0);
        assert_eq!(cpu.sp, 0xFD);
        assert_eq!(cpu.status, 0x24);
        assert_eq!(cpu.pc, 0);
    }

    // All flags that live in `status`; handy for looping in tests.
    // (BREAK and UNUSED are not stored flags, so they are left out.)
    const STORED_FLAGS: [u8; 6] = [CARRY, ZERO, INTERRUPT_DISABLE, DECIMAL, OVERFLOW, NEGATIVE];

    #[test]
    fn get_flag_reports_only_the_requested_flag() {
        let mut cpu = Cpu::new();
        for flag in STORED_FLAGS {
            cpu.status = flag;
            assert!(cpu.get_flag(flag));
            for other in STORED_FLAGS {
                if flag != other {
                    assert!(!cpu.get_flag(other));
                }
            }
        }
    }

    #[test]
    fn set_flag_sets_each_flag() {
        let mut cpu = Cpu::new();
        cpu.status = 0;
        for flag in STORED_FLAGS {
            cpu.set_flag(flag, true);
            assert!(cpu.get_flag(flag));
        }
        // Sanity check: all flags except bits 4 and 5 are set, and
        // thus equal to 0xCF.
        assert_eq!(0xCF, cpu.status);
    }

    #[test]
    fn set_flag_clears_each_flag() {
        let mut cpu = Cpu::new();
        cpu.status = 0xCF;
        for flag in STORED_FLAGS {
            cpu.set_flag(flag, false);
            assert!(!cpu.get_flag(flag));
        }
        // Sanity check: all flags should be disabled, and thus equal
        // to zero.
        assert_eq!(0, cpu.status);
    }

    #[test]
    fn set_flag_leaves_other_bits_untouched() {
        let mut cpu = Cpu::new();

        cpu.status = 0x00;
        cpu.set_flag(ZERO, true);
        for flag in STORED_FLAGS {
            if flag == ZERO {
                assert!(cpu.get_flag(flag));
            } else {
                assert!(!cpu.get_flag(flag));
            }
        }

        cpu.status = 0xFF;
        cpu.set_flag(ZERO, false);
        for flag in STORED_FLAGS {
            if flag == ZERO {
                assert!(!cpu.get_flag(flag));
            } else {
                assert!(cpu.get_flag(flag));
            }
        }
    }

    #[test]
    fn set_flag_is_idempotent() {
        let mut cpu = Cpu::new();
        let original_status = cpu.status;

        // depends on 0x24 having I set
        cpu.set_flag(ZERO, false);
        cpu.set_flag(INTERRUPT_DISABLE, true);

        assert_eq!(original_status, cpu.status);
    }

    #[test]
    fn update_zero_and_negative_for_zero_result() {
        let mut cpu = Cpu::new();

        cpu.update_zero_and_negative(0x00);

        assert!(cpu.get_flag(ZERO));
        assert!(!cpu.get_flag(NEGATIVE));
    }

    #[test]
    fn update_zero_and_negative_for_positive_result() {
        let mut cpu = Cpu::new();

        cpu.update_zero_and_negative(0x01);

        assert!(!cpu.get_flag(ZERO));
        assert!(!cpu.get_flag(NEGATIVE));

        cpu.update_zero_and_negative(0x7F);

        assert!(!cpu.get_flag(ZERO));
        assert!(!cpu.get_flag(NEGATIVE));
    }

    #[test]
    fn update_zero_and_negative_for_negative_result() {
        let mut cpu = Cpu::new();

        cpu.update_zero_and_negative(0x80);

        assert!(!cpu.get_flag(ZERO));
        assert!(cpu.get_flag(NEGATIVE));

        cpu.update_zero_and_negative(0xFF);

        assert!(!cpu.get_flag(ZERO));
        assert!(cpu.get_flag(NEGATIVE));
    }

    #[test]
    fn update_zero_and_negative_clears_stale_flags() {
        let mut cpu = Cpu::new();
        let combined_flags = ZERO | NEGATIVE;

        // Both flags start set, so there is something to clear.
        cpu.status = combined_flags;
        cpu.update_zero_and_negative(0x01);
        assert_eq!(0, cpu.status);

        // Both flags start set; 0x00 should keep ZERO and clear NEGATIVE.
        cpu.status = combined_flags;
        cpu.update_zero_and_negative(0x00);
        assert_eq!(ZERO, cpu.status);

        // Both flags start set; 0x82 should clear ZERO and keep NEGATIVE.
        cpu.status = combined_flags;
        cpu.update_zero_and_negative(0x82);
        assert_eq!(NEGATIVE, cpu.status);
    }

    #[test]
    fn update_zero_and_negative_leaves_other_flags_untouched() {
        let mut cpu = Cpu::new();
        let initial_flags = CARRY | OVERFLOW | INTERRUPT_DISABLE | DECIMAL;

        cpu.status = initial_flags;

        cpu.update_zero_and_negative(0x00);
        assert_eq!(initial_flags & cpu.status, initial_flags);

        cpu.update_zero_and_negative(0x82);
        assert_eq!(initial_flags & cpu.status, initial_flags);
    }

    #[test]
    fn read_u16_combines_bytes_little_endian() {
        let mut bus = MockBus::new();
        bus.write(0x2000, 0x34); // low byte
        bus.write(0x2001, 0x12); // high byte

        assert_eq!(0x1234, read_u16(&mut bus, 0x2000));
    }

    #[test]
    fn read_u16_reads_only_the_two_bytes_at_address() {
        let mut bus = MockBus::new();

        bus.write(0x1FFF, 0xEF);
        bus.write(0x2000, 0x34);
        bus.write(0x2001, 0x12);
        bus.write(0x2002, 0xCD);

        assert_eq!(0x1234, read_u16(&mut bus, 0x2000));
    }

    #[test]
    fn read_u16_wraps_at_top_of_memory() {
        // Low byte at 0xFFFF, high byte at 0x0000. Must not panic.
        let mut bus = MockBus::new();
        bus.write(0xFFFF, 0x34);
        bus.write(0x0000, 0x12);

        assert_eq!(0x1234, read_u16(&mut bus, 0xFFFF));
    }

    #[test]
    fn push_writes_at_stack_address_then_decrements_sp() {
        let mut cpu = Cpu::new(); // sp = 0xFD
        let mut bus = MockBus::new();

        cpu.push(&mut bus, 0xAB);

        assert_eq!(0xAB, bus.read(0x01FD));
        assert_eq!(0xFC, cpu.sp);
    }

    #[test]
    fn push_twice_uses_consecutive_lower_addresses() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.push(&mut bus, 0xAB);
        cpu.push(&mut bus, 0xCD);

        assert_eq!(0xAB, bus.read(0x01FD));
        assert_eq!(0xCD, bus.read(0x01FC));
        assert_eq!(0xFB, cpu.sp);
    }

    #[test]
    fn push_wraps_sp_within_page_one() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.sp = 0x00;
        cpu.push(&mut bus, 0xAB);

        assert_eq!(0xAB, bus.read(0x0100));
        assert_eq!(0xFF, cpu.sp);
    }

    #[test]
    fn pull_returns_the_last_pushed_byte() {
        let mut cpu = Cpu::new(); // sp = 0xFD
        let mut bus = MockBus::new();

        cpu.push(&mut bus, 0xAB);

        assert_eq!(0xAB, cpu.pull(&mut bus));
        assert_eq!(0xFD, cpu.sp);
    }

    #[test]
    fn pull_returns_bytes_in_reverse_order() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.push(&mut bus, 0xAB);
        cpu.push(&mut bus, 0xCD);

        assert_eq!(0xCD, cpu.pull(&mut bus));
        assert_eq!(0xAB, cpu.pull(&mut bus));
    }

    #[test]
    fn pull_wraps_sp_within_page_one() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.sp = 0xFF;
        bus.write(0x0100, 0xAB);

        assert_eq!(0xAB, cpu.pull(&mut bus));
        assert_eq!(0x00, cpu.sp);
    }

    #[test]
    fn push_u16_stores_high_byte_at_higher_address() {
        let mut cpu = Cpu::new(); // sp = 0xFD
        let mut bus = MockBus::new();

        cpu.push_u16(&mut bus, 0x1234);

        assert_eq!(0x12, bus.read(0x01FD));
        assert_eq!(0x34, bus.read(0x01FC));
        assert_eq!(0xFB, cpu.sp);
    }

    #[test]
    fn push_u16_wraps_sp_within_page_one() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.sp = 0x00;
        cpu.push_u16(&mut bus, 0x1234);

        assert_eq!(0x12, bus.read(0x0100));
        assert_eq!(0x34, bus.read(0x01FF));
        assert_eq!(0xFE, cpu.sp);
    }

    #[test]
    fn pull_u16_returns_the_value_pushed_by_push_u16() {
        let mut cpu = Cpu::new(); // sp = 0xFD
        let mut bus = MockBus::new();

        cpu.push_u16(&mut bus, 0x1234);

        assert_eq!(0x1234, cpu.pull_u16(&mut bus));
        assert_eq!(0xFD, cpu.sp);
    }

    #[test]
    fn pull_u16_wraps_sp_within_page_one() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.sp = 0xFF;
        bus.write(0x0101, 0x12);
        bus.write(0x0100, 0x34);

        assert_eq!(0x1234, cpu.pull_u16(&mut bus));
        assert_eq!(0x01, cpu.sp);
    }

    #[test]
    fn fetch_returns_byte_at_pc_and_advances_pc() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        bus.write(0x8000, 0xAB);

        assert_eq!(0xAB, cpu.fetch(&mut bus));
        assert_eq!(0x8001, cpu.pc);
    }

    #[test]
    fn fetch_reads_consecutive_bytes() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8000;

        bus.write(0x8000, 0xAB);
        bus.write(0x8001, 0xCD);

        assert_eq!(0xAB, cpu.fetch(&mut bus));
        assert_eq!(0xCD, cpu.fetch(&mut bus));
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn fetch_wraps_pc_at_top_of_memory() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0xFFFF;
        bus.write(0xFFFF, 0xAB);

        assert_eq!(0xAB, cpu.fetch(&mut bus));
        assert_eq!(0x0000, cpu.pc);
    }

    #[test]
    fn step_nop_advances_pc_and_takes_two_cycles() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        bus.write(0x8000, 0xEA);

        let cycles = cpu.step(&mut bus);

        assert_eq!(2, cycles);
        assert_eq!(0x8001, cpu.pc);
    }

    #[test]
    fn step_lda_immediate_loads_a() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;

        bus.write(0x8000, 0xA9);
        bus.write(0x8001, 0x05);

        let cycles = cpu.step(&mut bus);

        assert_eq!(2, cycles);
        assert_eq!(0x05, cpu.a);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn step_lda_immediate_updates_zero_and_negative() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8000;
        cpu.status = NEGATIVE;

        bus.write(0x8000, 0xA9);
        bus.write(0x8001, 0x00);

        cpu.step(&mut bus);

        assert_eq!(ZERO, cpu.status);

        bus.write(0x8002, 0xA9);
        bus.write(0x8003, 0x80);

        cpu.step(&mut bus);

        assert_eq!(NEGATIVE, cpu.status);

        bus.write(0x8004, 0xA9);
        bus.write(0x8005, 0x01);

        cpu.step(&mut bus);

        assert_eq!(0x00, cpu.status);

        bus.write(0x8006, 0xA9);
        bus.write(0x8007, 0xFF);

        cpu.step(&mut bus);

        assert_eq!(NEGATIVE, cpu.status);
    }

    #[test]
    fn step_lda_zero_page_loads_a() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;

        bus.write(0x8000, 0xA5); // LDA $0042
        bus.write(0x8001, 0x42); // operand: the zero-page address
        bus.write(0x0042, 0x5E); // the value the instruction loads

        let cycles = cpu.step(&mut bus);

        assert_eq!(3, cycles);
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn step_lda_zero_page_x_loads_a() {
        // X offsets the operand, wrapping within page 0. Assert the loaded
        // byte, pc, and the 4-cycle base cost.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        cpu.x = 0x02;

        bus.write(0x8000, 0xB5);
        bus.write(0x8001, 0xFF);
        bus.write(0x0001, 0x5E);

        let cycles = cpu.step(&mut bus);

        assert_eq!(4, cycles); // wrap doesn't cause a page penalty
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn step_lda_absolute_loads_a() {
        // The operand is a little-endian 16-bit address. Assert the loaded
        // byte, pc (three bytes past the opcode), and 4 cycles.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;

        bus.write(0x8000, 0xAD);
        bus.write(0x8001, 0x34);
        bus.write(0x8002, 0x12);
        bus.write(0x1234, 0x5E);

        let cycles = cpu.step(&mut bus);

        assert_eq!(4, cycles);
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn step_lda_absolute_x_loads_a() {
        // X offsets the absolute address without crossing a page. Assert
        // 4 cycles: no penalty.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        cpu.x = 0x02;

        bus.write(0x8000, 0xBD);
        bus.write(0x8001, 0xA9);
        bus.write(0x8002, 0x12);
        bus.write(0x12AB, 0x5E);

        let cycles = cpu.step(&mut bus);

        assert_eq!(4, cycles);
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn step_lda_absolute_x_page_cross_costs_an_extra_cycle() {
        // An operand ending in 0xFF with x = 0x01 lands on the next page.
        // Assert the loaded byte and 5 cycles.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        cpu.x = 0x01;

        bus.write(0x8000, 0xBD);
        bus.write(0x8001, 0xFF);
        bus.write(0x8002, 0x01);
        bus.write(0x0200, 0x5E);

        let cycles = cpu.step(&mut bus);

        assert_eq!(5, cycles);
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn step_lda_absolute_y_loads_a() {
        // Y offsets the absolute address without crossing a page. Assert
        // 4 cycles: no penalty.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        cpu.y = 0x06;

        bus.write(0x8000, 0xB9);
        bus.write(0x8001, 0x34);
        bus.write(0x8002, 0x12);
        bus.write(0x123A, 0x5E);

        let cycles = cpu.step(&mut bus);

        assert_eq!(4, cycles);
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn step_lda_indexed_indirect_loads_a() {
        // X offsets the pointer's location in page 0, and the 16-bit value
        // at the pointer is the effective address. Assert the loaded byte,
        // pc, and 6 cycles.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        cpu.x = 0x04;

        bus.write(0x8000, 0xA1);
        bus.write(0x8001, 0xCD);
        bus.write(0x00D1, 0x34);
        bus.write(0x00D2, 0x12);
        bus.write(0x1234, 0x5E);

        let cycles = cpu.step(&mut bus);

        assert_eq!(6, cycles);
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn step_lda_indirect_indexed_loads_a() {
        // The 16-bit value at the zero-page pointer is the base address;
        // Y offsets it. Assert the loaded byte, pc, and 5 cycles.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8000;
        cpu.y = 0x09;

        bus.write(0x8000, 0xB1);
        bus.write(0x8001, 0xCD);
        bus.write(0x00CD, 0x34);
        bus.write(0x00CE, 0x12);
        bus.write(0x123D, 0x5E);

        let cycles = cpu.step(&mut bus);

        assert_eq!(5, cycles);
        assert_eq!(0x5E, cpu.a);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    #[should_panic(expected = "unimplemented opcode 0xFF at 0x8000")]
    fn step_panics_on_unimplemented_opcode() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8000;
        bus.write(0x8000, 0xFF);

        cpu.step(&mut bus);
    }

    #[test]
    fn reset_loads_pc_from_reset_vector() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        bus.write(0xFFFC, 0x34); // low byte
        bus.write(0xFFFD, 0x12); // high byte

        cpu.reset(&mut bus);

        assert_eq!(cpu.pc, 0x1234);
    }

    #[test]
    fn reset_decrements_sp_by_three() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.sp = 0x80;

        cpu.reset(&mut bus);

        assert_eq!(0x7D, cpu.sp);
    }

    #[test]
    fn reset_wraps_sp_on_underflow() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.sp = 0x01;

        cpu.reset(&mut bus);

        assert_eq!(0xFE, cpu.sp);
    }

    #[test]
    fn reset_sets_interrupt_disable() {
        // Start with status = 0 so the test can't pass on new()'s I flag.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.status = 0x00;
        cpu.reset(&mut bus);

        assert_eq!(INTERRUPT_DISABLE, cpu.status);

        let other_flags = CARRY | ZERO | DECIMAL | OVERFLOW | NEGATIVE;
        cpu.status = other_flags;
        cpu.reset(&mut bus);

        assert_eq!(other_flags | INTERRUPT_DISABLE, cpu.status);
    }

    #[test]
    fn reset_leaves_registers_unchanged() {
        let expected_a = 0x80;
        let expected_x = 0x1F;
        let expected_y = 0x2B;

        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.a = expected_a;
        cpu.x = expected_x;
        cpu.y = expected_y;

        cpu.reset(&mut bus);

        assert_eq!(expected_a, cpu.a);
        assert_eq!(expected_x, cpu.x);
        assert_eq!(expected_y, cpu.y);
    }

    #[test]
    fn reset_does_not_write_to_stack() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        let sentinel = 0x80;

        for addr in 0x0100..=0x01FF {
            bus.write(addr, sentinel);
        }

        cpu.reset(&mut bus);

        for addr in 0x100..=0x01FF {
            assert_eq!(sentinel, bus.read(addr));
        }
    }
}
