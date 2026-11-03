# 6502 CPU Implementation Plan

Implementation and test plan for the NES CPU (Ricoh 2A03: a 6502 core without decimal mode). Design decisions and the reasoning behind them are in [ADR-001](adr.md); this document says what we build and in what order.

Key decisions this plan relies on (details in the ADR):

- `Bus` is a trait with `read(&mut self, ..)` and `write(&mut self, ..)` (D2).
- `Cpu` holds registers only; the bus is passed into each call (D3).
- `step()` runs one whole instruction and returns its cycle cost (D4).
- Status is a `u8` with named bit masks (D5). Decimal mode is not implemented (D6).

## Implementation Plan

### Phase 1: CPU Core Foundations

1.  **Define CPU state** (`src/cpu.rs`)
    *   `Cpu` struct with `a`, `x`, `y` (`u8`), `pc` (`u16`), `sp` (`u8`), `status` (`u8`).
    *   Status bit masks: `CARRY` (bit 0), `ZERO` (1), `INTERRUPT_DISABLE` (2), `DECIMAL` (3), `OVERFLOW` (6), `NEGATIVE` (7). Bit 4 (`BREAK`) is never stored in `status`; bit 5 is always stored as 1 (hence the `$24` power-on value). The pushed copy on the stack is built at push time (see Technical Notes).
    *   Helpers: `get_flag(mask) -> bool`, `set_flag(mask, bool)` (clearing is `set_flag(mask, false)`), and `update_zero_and_negative(result)`.
    *   `Cpu::new()` with the power-on state: `a = x = y = 0`, `sp = $FD`, `status = $24` (I set, bit 5 set), `pc = 0` until `reset()` loads it from the bus.
2.  **Memory bus interface** (`src/bus.rs`)
    *   Change the existing stub to `read(&mut self, address: u16) -> u8` and `write(&mut self, address: u16, value: u8)`.
    *   Update `MockBus` accordingly (flat 64 KiB array; no `RefCell` needed).
    *   Add CPU-side helpers built on the bus: read a little-endian `u16`, push / pull a byte on the stack (`$0100 + sp`), push / pull a `u16`.
3.  **Execution loop skeleton**
    *   `reset(&mut self, bus: &mut impl Bus)`: load `pc` from `$FFFC/$FFFD`, set I, `sp -= 3` (no stack writes).
    *   `step(&mut self, bus: &mut impl Bus) -> u8`: fetch the opcode at `pc`, advance `pc`, decode, execute, return cycles.
    *   Until Phase 2 exists, `step()` handles only a few opcodes (e.g. `NOP`, `LDA #imm`) and panics with the opcode and address on anything else.

### Phase 2: Addressing Modes & Instruction Set

1.  **Addressing modes** (`src/cpu/addressing.rs`): all 13 (table in Technical Notes). Each resolves to an effective address (or the value / register for Immediate, Implied, Accumulator) and reports whether a page boundary was crossed.
2.  **Opcode table** (`src/cpu/instruction_set.rs`): 256 entries of mnemonic, addressing mode, base cycles, page-cross penalty flag. Fill official opcodes first.
3.  **Instructions**, grouped: load/store, transfer, stack, logic (`AND`/`ORA`/`EOR`/`BIT`), arithmetic (`ADC`/`SBC`/`CMP`/`CPX`/`CPY`/`INC`/`DEC`...), shifts/rotates, jumps and calls (`JMP`/`JSR`/`RTS`), branches, flag instructions, `BRK`/`RTI`/`NOP`. `ADC`/`SBC` are always binary (D6).
4.  **Interrupts**: `NMI`, `IRQ`, `RESET`, and `BRK` (sequences in Technical Notes). The CPU exposes pending-interrupt state; how the PPU/APU raise it is decided in a later ADR.

### Phase 3: Cycle Counting

1.  Base cost comes from the opcode table.
2.  Add +1 for page-crossing reads on Absolute,X / Absolute,Y / (zp),Y; branches cost +1 when taken and +1 more if the target is on a different page.
3.  `step()` returns the total; a running `cycles_elapsed` total is kept on `Cpu` (needed to compare against the `nestest` log).

### Phase 4: Validation & Unofficial Opcodes

1.  Run `nestest` in automation mode (start at `$C000`) and diff our trace against the reference log line by line.
2.  Implement the unofficial opcodes `nestest` requires (`LAX`, `SAX`, `DCP`, `ISB`, `SLO`, `RLA`, `SRE`, `RRA`, multi-byte `NOP`s, `SBC` alias at `$EB`).
3.  Replace the Phase 1 "panic on unknown opcode" with full table coverage; keep the panic for truly unsupported (KIL/unstable) opcodes.

---

## Test Plan

All unit tests use a flat 64 KiB `MockBus`.

### 1. Unit Testing
*   **State and flags**: power-on values; each flag set / clear / get independently; Z and N derived correctly (`$00`, `$80`, `$7F`).
*   **Bus helpers**: little-endian `u16` read; stack push / pull round trip; push is at `$0100 + sp` and decrements `sp`; `sp` wraps within page 1.
*   **Addressing modes**: given a memory layout and register values, each mode yields the expected effective address. Include the edge cases: zero-page indexing wraps within page 0, `JMP ($xxFF)` reads the high byte from `$xx00`, page-cross detection for Absolute,X/Y and (zp),Y, and branch offsets that are negative.
*   **Instructions**: result, memory / register state, and flags (Z, N, C, V) per instruction; `ADC`/`SBC` carry and overflow including boundary values (`$7F + $01`, `$FF + $01`, `$80 - $01`).
*   **Cycles**: `step()` returns the documented count, including penalties.

### 2. Integration Testing
*   **Hand-assembled programs**: load a short byte sequence at `$8000`, set the reset vector, run `reset()` then N steps, assert final registers, memory, and total cycles.
*   **Interrupts**: trigger NMI / IRQ / BRK and verify the pushed PC and status (including B), the I flag, `sp`, and where `pc` lands.
*   **Stack subroutines**: `JSR` / `RTS` and `BRK` / `RTI` round trips.

### 3. Accuracy Verification
*   **`nestest`**: per-instruction trace diff (pc, a, x, y, status, sp, cycle count) against the reference log. This is the main correctness gate.
*   **Opcode table audit**: a test that checks every official opcode's length and cycle count against a trusted reference table.

---

## Technical Notes

### Registers

| Register | Size | Notes |
| --- | --- | --- |
| A | 8-bit | Accumulator |
| X, Y | 8-bit | Index registers |
| PC | 16-bit | Program counter |
| SP | 8-bit | Stack pointer; the stack lives at `$0100–$01FF`, address = `$0100 + SP`, grows downward |
| P | 8-bit | Status register |

```mermaid
graph TD
    subgraph "6502 CPU Registers"
        A["Accumulator (A) <br/> 8-bit"]
        X["X Register (Index) <br/> 8-bit"]
        Y["Y Register (Index) <br/> 8-bit"]
        PC["Program Counter (PC) <br/> 16-bit"]
        SP["Stack Pointer (SP) <br/> 8-bit"]
        ST["Status Register (P) <br/> 8-bit"]
    end
```

### Status Register (P)

Bits are numbered from 0, starting at the least significant bit, so "bit 4" is the fifth bit from the right and is the mask `1 << 4`. Bit layout, bit 7 to bit 0: `N V - B D I Z C`. Throughout this document a bare letter means that flag: "set I" means set the Interrupt Disable bit of `status`, and "I is set" means that bit is 1. (`-` is the unused bit.)

```mermaid
flowchart LR
    B7["bit 7<br/>N Negative"] --- B6["bit 6<br/>V Overflow"] --- B5["bit 5<br/>unused (always 1 when pushed)"] --- B4["bit 4<br/>B Break (stack copy only)"] --- B3["bit 3<br/>D Decimal (no effect on NES)"] --- B2["bit 2<br/>I Interrupt Disable"] --- B1["bit 1<br/>Z Zero"] --- B0["bit 0<br/>C Carry"]
```

*   Bits 4 and 5 are **not** physical flags on the chip. In our `status` byte, bit 4 is always 0 and bit 5 is always 1; the pushed copy on the stack is built as:

    | Source of push | Bit 5 | Bit 4 (B) |
    | --- | --- | --- |
    | `PHP`, `BRK` | 1 | 1 |
    | IRQ, NMI | 1 | 0 |

*   `PLP` and `RTI` drop bit 4 of the pulled byte and force bit 5 to 1.
*   D can be set / cleared, but `ADC`/`SBC` ignore it on the NES.

### Memory Map (CPU address space)

The diagram lists regions from the highest address down to `$0000`.

```mermaid
flowchart TD
    subgraph MAP ["NES CPU Memory Map (high to low)"]
        direction TB
        ROM["$8000 - $FFFF<br/>PRG-ROM (cartridge, mapper-controlled)<br/>vectors at $FFFA-$FFFF"]
        PRGRAM["$6000 - $7FFF<br/>PRG-RAM / save RAM (cartridge)"]
        EXP["$4020 - $5FFF<br/>Expansion / mapper registers"]
        IO["$4000 - $401F<br/>APU and I/O registers<br/>($4014 OAM DMA, $4016/$4017 controllers)"]
        PPU["$2000 - $3FFF<br/>PPU registers ($2000-$2007)<br/>mirrored every 8 bytes"]
        RAM["$0000 - $1FFF<br/>2 KiB internal RAM<br/>mirrored every $0800"]
    end

    ROM --- PRGRAM --- EXP --- IO --- PPU --- RAM

    style ROM fill:#bbf,stroke:#333,stroke-width:2px
    style PRGRAM fill:#bbf,stroke:#333,stroke-width:2px
    style EXP fill:#bbf,stroke:#333,stroke-width:2px
    style IO fill:#fcf,stroke:#333,stroke-width:2px
    style PPU fill:#bfb,stroke:#333,stroke-width:2px
    style RAM fill:#fdb,stroke:#333,stroke-width:2px
```

Inside RAM: `$0000–$00FF` is the zero page, `$0100–$01FF` is the stack, `$0200–$07FF` is general purpose.

Vectors (little-endian, in PRG-ROM): NMI `$FFFA/$FFFB`, RESET `$FFFC/$FFFD`, IRQ/BRK `$FFFE/$FFFF`.

The CPU does not know any of this; address decoding and mirroring belong to the real `Bus` implementation. `MockBus` is flat RAM.

### Addressing Modes

Addressing modes determine the **effective address (EA)**, or the operand itself, for an instruction. "Bytes" is the total instruction length.

| Mode | Syntax | Bytes | Effective address / operand | Notes |
| --- | --- | --- | --- | --- |
| Implied | `CLC` | 1 | none | |
| Accumulator | `ASL A` | 1 | operand is A | |
| Immediate | `LDA #$05` | 2 | EA = address of the operand byte (`pc + 1`) | |
| Zero Page | `LDA $02` | 2 | EA = `$00nn` | |
| Zero Page,X | `LDA $02,X` | 2 | EA = `(nn + X) & $FF` | wraps within page 0 |
| Zero Page,Y | `LDX $02,Y` | 2 | EA = `(nn + Y) & $FF` | wraps within page 0 |
| Absolute | `LDA $1234` | 3 | EA = `$1234` | |
| Absolute,X | `LDA $1234,X` | 3 | EA = `$1234 + X` | +1 cycle on page cross (reads) |
| Absolute,Y | `LDA $1234,Y` | 3 | EA = `$1234 + Y` | +1 cycle on page cross (reads) |
| Indirect | `JMP ($1234)` | 3 | EA = 16-bit value stored at `$1234/$1235` | `JMP` only. Bug: if the pointer is at `$xxFF`, the high byte comes from `$xx00` |
| Indexed Indirect | `LDA ($02,X)` | 2 | pointer at zero page `(nn + X) & $FF`; EA = the 16-bit value there | pointer bytes wrap within page 0 |
| Indirect Indexed | `LDA ($02),Y` | 2 | pointer at zero page `nn`; EA = 16-bit value there `+ Y` | pointer bytes wrap within page 0; +1 cycle on page cross (reads) |
| Relative | `BNE label` | 2 | EA = `pc_after_instruction + signed offset` | branches only; +1 if taken, +1 more if the page changes |

Store instructions and read-modify-write instructions pay the indexed-mode extra cycle unconditionally; the page-cross penalty applies only to instructions that merely read.

Worked examples with memory tables and step-by-step arithmetic are in [addressing-modes.md](addressing-modes.md).

Diagrams of what each mode does in memory, with example values (sources are the `.mermaid` files next to the SVGs):
[Implied](diagrams/addressing-implied.mermaid.svg),
[Accumulator](diagrams/addressing-accumulator.mermaid.svg),
[Immediate](diagrams/addressing-immediate.mermaid.svg),
[Zero Page](diagrams/addressing-zero-page.mermaid.svg),
[Zero Page,X](diagrams/addressing-zero-page-x.mermaid.svg),
[Zero Page,Y](diagrams/addressing-zero-page-y.mermaid.svg),
[Absolute](diagrams/addressing-absolute.mermaid.svg),
[Absolute,X](diagrams/addressing-absolute-x.mermaid.svg),
[Absolute,Y](diagrams/addressing-absolute-y.mermaid.svg),
[Indirect](diagrams/addressing-indirect.mermaid.svg),
[Indexed Indirect](diagrams/addressing-indexed-indirect.mermaid.svg),
[Indirect Indexed](diagrams/addressing-indirect-indexed.mermaid.svg),
[Relative](diagrams/addressing-relative.mermaid.svg).

### Interrupts

All interrupts push to the stack, set I, and load `pc` from a vector. NMI and IRQ/BRK take 7 cycles.

| Event | Pushes | Vector | Notes |
| --- | --- | --- | --- |
| NMI | PC high, PC low, P (B=0, bit 5=1) | `$FFFA` | Edge-triggered, not maskable |
| RESET | nothing is written; `sp -= 3` | `$FFFC` | Sets I; registers A, X, Y unchanged |
| IRQ | PC high, PC low, P (B=0, bit 5=1) | `$FFFE` | Level-triggered; ignored while I is set |
| BRK | PC+2 high, PC+2 low, P (B=1, bit 5=1) | `$FFFE` | Software; the byte after `BRK` is padding, which is why PC+2 is pushed |

`RTI` pulls P (dropping bit 4 and forcing bit 5 to 1), then pulls PC. Unlike `RTS`, it does not add 1 to the pulled PC.

### Power-on State

`a = x = y = 0`, `sp = $FD`, `status = $24`, `pc` from the RESET vector. For the `nestest` automation run, `pc` is forced to `$C000` and the expected cycle count starts at 7.
