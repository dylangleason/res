use super::Cpu;
use super::bytes_to_address;
use crate::bus::Bus;

/// How an instruction finds its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressingMode {
    Implied,
    Accumulator,
    Immediate,
    ZeroPage,
    ZeroPageX,
    ZeroPageY,
    Absolute,
    AbsoluteX,
    AbsoluteY,
    Indirect,
    IndexedIndirect,
    IndirectIndexed,
    Relative,
}

impl Cpu {
    /// Returns the effective address of the operand for `mode` and whether
    /// computing it crossed a page boundary, and advances `pc` past the
    /// operand bytes. Call it after fetching the opcode.
    ///
    /// Supports every mode except `Implied` and `Accumulator`. The flag is
    /// `true` only when `AbsoluteX`, `AbsoluteY`, `IndirectIndexed` or
    /// `Relative` lands on a different page than its base address. For
    /// `Relative` the base is the address after the operand, and the result is
    /// the branch target whether or not the branch is taken. See
    /// `docs/addressing-modes.md` for the wrapping rules of each mode.
    ///
    /// # Panics
    ///
    /// On `Implied` and `Accumulator`, which have no operand address, with a
    /// message like `Implied has no operand address`. The caller is expected
    /// not to resolve those modes.
    pub(super) fn resolve_address(
        &mut self,
        bus: &mut impl Bus,
        mode: AddressingMode,
    ) -> (u16, bool) {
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
            AddressingMode::Relative => {
                let signed_offset = self.fetch(bus) as i8;
                let address = self.pc.wrapping_add_signed(signed_offset as i16);

                (address, high_bytes_not_equal(address, self.pc))
            }
            AddressingMode::Implied | AddressingMode::Accumulator => {
                panic!("{:?} has no operand address", mode);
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
}

/// Returns true if high bytes of `a` and `b` are not equal.
fn high_bytes_not_equal(a: u16, b: u16) -> bool {
    a >> 8 != b >> 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::tests::MockBus;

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
    fn resolve_relative_adds_positive_offset_to_next_address() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();
        cpu.pc = 0x8001;
        bus.write(0x8001, 0x05); // offset +5

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::Relative);

        assert_eq!(0x8007, address); // 0x8002 + 5
        assert!(!page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_relative_negative_offset_branches_backward() {
        // Offset 0xFB is -5: 0x8002 - 5 = 0x7FFD. Different page, so the flag
        // is true.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        bus.write(0x8001, 0xFB);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::Relative);

        assert_eq!(0x7FFD, address);
        assert!(page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_relative_backward_within_page() {
        // Offset 0xFE is -2: 0x8002 - 2 = 0x8000. Same page, flag is false.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;
        bus.write(0x8001, 0xFE);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::Relative);

        assert_eq!(0x8000, address);
        assert!(!page_crossed);
        assert_eq!(0x8002, cpu.pc);
    }

    #[test]
    fn resolve_relative_reports_forward_page_cross() {
        // Operand at 0x80FE, so the next address is 0x80FF. Offset +5 gives
        // 0x8104: a different page, flag is true.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x80FE;
        bus.write(0x80FE, 0x05);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::Relative);

        assert_eq!(0x8104, address);
        assert!(page_crossed);
        assert_eq!(0x080FF, cpu.pc);
    }

    #[test]
    fn resolve_relative_wraps_at_top_of_memory() {
        // Operand at 0xFFFE, so the next address is 0xFFFF. Offset +1 wraps to
        // 0x0000, flag is true.
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0xFFFE;
        bus.write(0xFFFE, 0x01);

        let (address, page_crossed) = cpu.resolve_address(&mut bus, AddressingMode::Relative);

        assert_eq!(0x0000, address);
        assert!(page_crossed);
        assert_eq!(0xFFFF, cpu.pc);
    }

    #[test]
    #[should_panic(expected = "Implied has no operand address")]
    fn resolve_implied_panics() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;

        cpu.resolve_address(&mut bus, AddressingMode::Implied);
    }

    #[test]
    #[should_panic(expected = "Accumulator has no operand address")]
    fn resolve_accumulator_panics() {
        let mut cpu = Cpu::new();
        let mut bus = MockBus::new();

        cpu.pc = 0x8001;

        cpu.resolve_address(&mut bus, AddressingMode::Accumulator);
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
}
