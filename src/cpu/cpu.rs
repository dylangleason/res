use super::addressing::AddressingMode;
use crate::bus::Bus;

const CARRY: u8 = 1 << 0;
const ZERO: u8 = 1 << 1;
const INTERRUPT_DISABLE: u8 = 1 << 2;
const DECIMAL: u8 = 1 << 3;
const BREAK: u8 = 1 << 4;
const UNUSED: u8 = 1 << 5;
const OVERFLOW: u8 = 1 << 6;
const NEGATIVE: u8 = 1 << 7;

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

/// Returns true if high bytes of `a` and `b` are not equal.
fn high_bytes_not_equal(a: u16, b: u16) -> bool {
    a >> 8 != b >> 8
}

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

    /// Returns the effective address of the operand for `mode` and whether
    /// computing it crossed a page boundary, and advances `pc` past the
    /// operand bytes. Call it after fetching the opcode.
    ///
    /// Supports `Immediate`, `ZeroPage`, `ZeroPageX`, `ZeroPageY`, `Absolute`,
    /// `AbsoluteX`, `AbsoluteY`, `Indirect`, `IndexedIndirect` and
    /// `IndirectIndexed` so far. The flag is `true` only when `AbsoluteX`,
    /// `AbsoluteY` or `IndirectIndexed` lands on a different page than its
    /// base address. See `docs/addressing-modes.md` for the wrapping rules of
    /// each mode.
    ///
    /// # Panics
    ///
    /// On any other mode.
    fn resolve_address(&mut self, bus: &mut impl Bus, mode: AddressingMode) -> (u16, bool) {
        match mode {
            AddressingMode::Immediate => {
                let address = self.pc;
                self.pc = self.pc.wrapping_add(1);
                (address, false)
            }
            AddressingMode::ZeroPage => (self.fetch(bus) as u16, false),
            AddressingMode::ZeroPageX => self.zero_page_address_for_register(bus, self.x),
            AddressingMode::ZeroPageY => self.zero_page_address_for_register(bus, self.y),
            AddressingMode::Absolute => {
                let low = self.fetch(bus);
                let high = self.fetch(bus);
                (bytes_to_address(high, low), false)
            }
            AddressingMode::AbsoluteX => self.absolute_address_for_register(bus, self.x),
            AddressingMode::AbsoluteY => self.absolute_address_for_register(bus, self.y),
            AddressingMode::IndexedIndirect => {
                let operand = self.fetch(bus);
                let pointer = operand.wrapping_add(self.x);
                let low = bus.read(pointer as u16);
                let high = bus.read(pointer.wrapping_add(1) as u16);

                (bytes_to_address(high, low), false)
            }
            AddressingMode::IndirectIndexed => {
                let pointer = self.fetch(bus);
                let low = bus.read(pointer as u16);
                let high = bus.read(pointer.wrapping_add(1) as u16);
                let base_address = bytes_to_address(high, low);
                let effective_address = base_address.wrapping_add(self.y as u16);

                (
                    effective_address,
                    high_bytes_not_equal(effective_address, base_address),
                )
            }
            AddressingMode::Indirect => {
                let low_ptr_low_byte = self.fetch(bus);
                let low_ptr_high_byte = self.fetch(bus);

                let low_pointer = bytes_to_address(low_ptr_high_byte, low_ptr_low_byte);
                let low = bus.read(low_pointer);

                // 6502 bug: the second pointer address wraps within the
                // pointer's page instead of carrying into the next one.
                // Real programs rely on it.
                let high_ptr_low_byte = low_ptr_low_byte.wrapping_add(1);
                let high_pointer = bytes_to_address(low_ptr_high_byte, high_ptr_low_byte);
                let high = bus.read(high_pointer);

                (bytes_to_address(high, low), false)
            }
            _ => {
                panic!("addressing mode {:?} not implemented!", mode);
            }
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

    /// Executes the instruction at `pc` and returns the CPU cycles it took.
    ///
    /// Supports only `NOP` (`0xEA`) and `LDA #imm` (`0xA9`), 2 cycles each.
    /// `pc` ends just past the instruction and its operand.
    ///
    /// # Panics
    ///
    /// On any other opcode, with a message giving the opcode and the address
    /// it was fetched from, e.g. `unimplemented opcode 0xFF at 0x8000`.
    fn step(&mut self, bus: &mut impl Bus) -> u8 {
        let address = self.pc;
        let opcode = self.fetch(bus);

        match opcode {
            0xEA => 2,
            0xA9 => {
                self.a = self.fetch(bus);
                self.update_zero_and_negative(self.a);
                2
            }
            _ => {
                panic!("unimplemented opcode 0x{:X} at 0x{:X}", opcode, address);
            }
        }
    }

    /// Resolves `ZeroPageX` and `ZeroPageY`: the operand plus `register`,
    /// wrapping within page 0.
    fn zero_page_address_for_register(&mut self, bus: &mut impl Bus, register: u8) -> (u16, bool) {
        let operand = self.fetch(bus);
        (operand.wrapping_add(register) as u16, false)
    }

    /// Resolves `AbsoluteX` and `AbsoluteY`: the 16-bit operand plus
    /// `register`, with the page-cross flag.
    fn absolute_address_for_register(&mut self, bus: &mut impl Bus, register: u8) -> (u16, bool) {
        let low = self.fetch(bus);
        let high = self.fetch(bus);
        let base_address = bytes_to_address(high, low);
        let effective_address = base_address.wrapping_add(register as u16);

        (
            effective_address,
            high_bytes_not_equal(effective_address, base_address),
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    // Maximum available RAM, 64 KB
    const AVAILABLE_MEMORY: usize = 65536;

    struct MockBus {
        memory: [u8; AVAILABLE_MEMORY],
    }

    impl MockBus {
        fn new() -> Self {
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
    #[should_panic(expected = "unimplemented opcode 0xFF at 0x8000")]
    fn step_panics_on_unimplemented_opcode() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8000;
        bus.write(0x8000, 0xFF);

        cpu.step(&mut bus);
    }

    #[test]
    fn resolve_immediate_returns_operand_address_and_advances_pc() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001; // just past the opcode at 0x8000

        let (address, _) = cpu.resolve_address(&mut bus, AddressingMode::Immediate);

        assert_eq!(0x8001, address);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_zero_page_returns_operand_byte_as_address() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        bus.write(0x8001, 0x42);

        let (address, _) = cpu.resolve_address(&mut bus, AddressingMode::ZeroPage);

        assert_eq!(0x0042, address);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_zero_page_x_adds_x_to_operand() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        cpu.x = 0x05;
        bus.write(0x8001, 0x10);

        let (address, _) = cpu.resolve_address(&mut bus, AddressingMode::ZeroPageX);

        assert_eq!(0x0015, address);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_zero_page_x_wraps_within_page_zero() {
        // Operand 0xFF with x = 0x02: address is 0x0001, not 0x0101.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.x = 0x02;
        bus.write(0x8001, 0xFF);

        let (address, _) = cpu.resolve_address(&mut bus, AddressingMode::ZeroPageX);

        assert_eq!(0x0001, address);
    }

    #[test]
    fn resolve_zero_page_y_adds_y_to_operand() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        cpu.y = 0x05;
        bus.write(0x8001, 0x10);

        let (address, _) = cpu.resolve_address(&mut bus, AddressingMode::ZeroPageY);

        assert_eq!(0x0015, address);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_zero_page_y_wraps_within_page_zero() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.y = 0x03;
        bus.write(0x8001, 0xFF);

        let (address, _) = cpu.resolve_address(&mut bus, AddressingMode::ZeroPageY);

        assert_eq!(0x0002, address);
    }

    #[test]
    fn resolve_absolute_x_adds_x_without_page_cross() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        cpu.x = 0x05;
        bus.write(0x8001, 0x30);
        bus.write(0x8002, 0x12);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::AbsoluteX);

        assert_eq!(0x1235, address);
        assert!(!page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_absolute_x_reports_page_cross() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.x = 0x01;

        bus.write(0x8001, 0xFF);
        bus.write(0x8002, 0x12);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::AbsoluteX);

        assert_eq!(0x1300, address);
        assert!(page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_absolute_x_wraps_at_top_of_memory() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.x = 0x01;

        bus.write(0x8001, 0xFF);
        bus.write(0x8002, 0xFF);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::AbsoluteX);

        assert_eq!(0x0000, address);
        assert!(page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_absolute_y_reports_page_cross() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.y = 0x01;

        bus.write(0x8001, 0xFF);
        bus.write(0x8002, 0x12);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::AbsoluteY);

        assert_eq!(0x1300, address);
        assert!(page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_absolute_y_adds_y_without_page_cross() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        cpu.y = 0x05;
        bus.write(0x8001, 0x30);
        bus.write(0x8002, 0x12);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::AbsoluteY);

        assert_eq!(0x1235, address);
        assert!(!page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_absolute_y_wraps_at_top_of_memory() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.y = 0x01;

        bus.write(0x8001, 0xFF);
        bus.write(0x8002, 0xFF);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::AbsoluteY);

        assert_eq!(0x0000, address);
        assert!(page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_indexed_indirect_reads_address_at_indexed_pointer() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        cpu.x = 0x04;
        bus.write(0x8001, 0x20); // operand: pointer base
        bus.write(0x0024, 0x74); // pointer 0x20 + 0x04, low byte
        bus.write(0x0025, 0x31); // high byte

        let (address, page_crossed) =
            cpu.resolve_address(&mut bus, AddressingMode::IndexedIndirect);

        assert_eq!(0x3174, address);
        assert!(!page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_indexed_indirect_wraps_pointer_within_page_zero() {
        // Operand 0xFF with x = 0x02: the pointer is at 0x0001, not 0x0101.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.x = 0x02;

        bus.write(0x8001, 0xFF);
        bus.write(0x0001, 0x34);
        bus.write(0x0002, 0x12);

        let (address, page_crossed) =
            cpu.resolve_address(&mut bus, AddressingMode::IndexedIndirect);

        assert_eq!(0x1234, address);
        assert!(!page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_indexed_indirect_wraps_high_byte_within_page_zero() {
        // Pointer at 0x00FF: low byte from 0x00FF, high byte from 0x0000.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.x = 0x10;

        bus.write(0x8001, 0xEF);
        bus.write(0x00FF, 0xCD);
        bus.write(0x0000, 0xAB);

        // decoy: a non-wrapping read would find this as the high-byte
        bus.write(0x0100, 0x12);

        let (address, page_crossed) =
            cpu.resolve_address(&mut bus, AddressingMode::IndexedIndirect);

        assert_eq!(0xABCD, address);
        assert!(!page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_indirect_indexed_adds_y_to_pointer_value() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        cpu.y = 0x05;
        bus.write(0x8001, 0x20); // operand: pointer location
        bus.write(0x0020, 0xF0); // pointer low byte
        bus.write(0x0021, 0x12); // pointer high byte

        let (address, page_crossed) =
            cpu.resolve_address(&mut bus, AddressingMode::IndirectIndexed);

        assert_eq!(0x12F5, address);
        assert!(!page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_indirect_indexed_reports_page_cross() {
        // Base address 0x12F0 with y = 0x20 lands on page 0x13.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.y = 0x20;

        bus.write(0x8001, 0x20);
        bus.write(0x0020, 0xF0);
        bus.write(0x0021, 0x12);

        let (address, page_crossed) =
            cpu.resolve_address(&mut bus, AddressingMode::IndirectIndexed);

        assert_eq!(0x1310, address);
        assert!(page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_indirect_indexed_wraps_pointer_high_byte_within_page_zero() {
        // Operand 0xFF: low byte from 0x00FF, high byte from 0x0000.
        // Put a decoy at 0x0100.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.y = 0x05;

        bus.write(0x8001, 0xFF);
        bus.write(0x00FF, 0xF0);
        bus.write(0x0000, 0x12);

        // decoy: high byte of effective address should be equal
        // to 0x12, not 0xAB.
        bus.write(0x0100, 0xAB);

        let (address, page_crossed) =
            cpu.resolve_address(&mut bus, AddressingMode::IndirectIndexed);

        assert_eq!(0x12F5, address);
        assert!(!page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_indirect_indexed_wraps_at_top_of_memory() {
        // Base address 0xFFFF with y = 0x01: the effective address wraps to
        // 0x0000.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        cpu.y = 0x01;

        bus.write(0x8001, 0x20);
        bus.write(0x0020, 0xFF);
        bus.write(0x0021, 0xFF);

        let (address, page_crossed) =
            cpu.resolve_address(&mut bus, AddressingMode::IndirectIndexed);

        assert_eq!(0x0000, address);
        assert!(page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_indirect_reads_address_stored_at_pointer() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        bus.write(0x8001, 0x10); // operand: pointer address, low byte
        bus.write(0x8002, 0x02); // operand: pointer address, high byte
        bus.write(0x0210, 0x74); // target address, low byte
        bus.write(0x0211, 0x31); // target address, high byte

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::Indirect);

        assert_eq!(0x3174, address);
        assert!(!page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_indirect_wraps_high_byte_within_the_same_page() {
        // Pointer 0x02FF: the target's high byte comes from 0x0200, not 0x0300.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;

        bus.write(0x8001, 0xFF);
        bus.write(0x8002, 0x02);
        bus.write(0x02FF, 0x74);
        bus.write(0x0200, 0x31);

        // decoy: read only if the page wrap is not emulated
        bus.write(0x0300, 0xAB);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::Indirect);

        assert_eq!(0x3174, address);
        assert!(!page_crossed);
        assert_eq!(0x8003, cpu.pc);
    }

    #[test]
    fn resolve_absolute_reads_address_low_byte_first() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        bus.write(0x8001, 0x34);
        bus.write(0x8002, 0x12);

        let (address, _) = cpu.resolve_address(&mut bus, AddressingMode::Absolute);

        assert_eq!(0x1234, address);
        assert_eq!(0x8003, cpu.pc);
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
