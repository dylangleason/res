use super::Cpu;
use super::addressing::AddressingMode;
use crate::bus::Bus;

/// The instructions the CPU can execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mnemonic {
    Nop,
    Lda,
}

/// What the CPU needs to know to decode one opcode byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opcode {
    /// Which instruction this opcode runs.
    pub mnemonic: Mnemonic,
    /// How the instruction finds its operand.
    pub mode: AddressingMode,
    /// Base cost in CPU cycles, without any penalties.
    pub cycles: u8,
    /// Whether the instruction costs one extra cycle when resolving its
    /// address crosses a page boundary.
    pub page_penalty: bool,
}

/// Returns the decoded opcode for `byte`, or `None` if it is not implemented
/// yet. Covers `NOP` and `LDA` in all 8 of its addressing modes so far.
pub fn decode(byte: u8) -> Option<Opcode> {
    match byte {
        0xEA => Some(Opcode {
            mnemonic: Mnemonic::Nop,
            mode: AddressingMode::Implied,
            cycles: 2,
            page_penalty: false,
        }),
        0xA9 => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::Immediate,
            cycles: 2,
            page_penalty: false,
        }),
        0xA5 => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::ZeroPage,
            cycles: 3,
            page_penalty: false,
        }),
        0xB5 => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::ZeroPageX,
            cycles: 4,
            page_penalty: false,
        }),
        0xAD => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::Absolute,
            cycles: 4,
            page_penalty: false,
        }),
        0xBD => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::AbsoluteX,
            cycles: 4,
            page_penalty: true,
        }),
        0xB9 => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::AbsoluteY,
            cycles: 4,
            page_penalty: true,
        }),
        0xA1 => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::IndexedIndirect,
            cycles: 6,
            page_penalty: false,
        }),
        0xB1 => Some(Opcode {
            mnemonic: Mnemonic::Lda,
            mode: AddressingMode::IndirectIndexed,
            cycles: 5,
            page_penalty: true,
        }),
        _ => None,
    }
}

impl Cpu {
    /// Loads the byte at `address` into the accumulator and sets the ZERO
    /// and NEGATIVE flags from it, via `update_zero_and_negative`. The other
    /// flags are unchanged.
    pub(super) fn lda(&mut self, bus: &mut impl Bus, address: u16) {
        self.a = bus.read(address);
        self.update_zero_and_negative(self.a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_nop() {
        let opcode = decode(0xEA).unwrap();

        assert_eq!(Mnemonic::Nop, opcode.mnemonic);
        assert_eq!(AddressingMode::Implied, opcode.mode);
        assert_eq!(2, opcode.cycles);
        assert!(!opcode.page_penalty);
    }

    #[test]
    fn decode_lda_in_every_addressing_mode() {
        // (byte, mode, base cycles, page penalty)
        let instructions = [
            (0xA9, AddressingMode::Immediate, 2, false),
            (0xA5, AddressingMode::ZeroPage, 3, false),
            (0xB5, AddressingMode::ZeroPageX, 4, false),
            (0xAD, AddressingMode::Absolute, 4, false),
            (0xBD, AddressingMode::AbsoluteX, 4, true),
            (0xB9, AddressingMode::AbsoluteY, 4, true),
            (0xA1, AddressingMode::IndexedIndirect, 6, false),
            (0xB1, AddressingMode::IndirectIndexed, 5, true),
        ];

        for instruction in instructions {
            let opcode = decode(instruction.0).unwrap();

            assert_eq!(Mnemonic::Lda, opcode.mnemonic);
            assert_eq!(instruction.1, opcode.mode);
            assert_eq!(instruction.2, opcode.cycles);
            assert_eq!(instruction.3, opcode.page_penalty);
        }
    }

    #[test]
    fn decode_returns_none_for_unimplemented_opcode() {
        assert!(decode(0xFF).is_none());
        assert!(decode(0xAA).is_none());
    }
}
