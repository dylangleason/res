# ADR-001: Core Architecture of the NES Emulator

- **Status**: Accepted
- **Date**: 2026-10-19
- **Scope**: CPU, bus, and the system-level structure that connects them. PPU, APU, mappers, and the frontend each get their own ADR when we reach them.

## Context

We are building an NES emulator in Rust. The project is also a learning vehicle: the author is new to both Rust and 6502/NES hardware, and writes the code by hand. That favors designs that are simple, explicit, and easy to test in isolation over designs that are maximally accurate or maximally clever.

Hardware facts that constrain the design:

- The CPU is a Ricoh 2A03: a 6502 core **without decimal mode** (the D flag exists, but `ADC`/`SBC` ignore it), plus the APU and DMA on the same die.
- The CPU talks to everything (RAM, PPU registers, APU/IO, cartridge) through one 16-bit address bus. Address decoding and mirroring live outside the CPU.
- **Reads can have side effects.** Reading `$2002` (PPUSTATUS) clears the vblank flag and the write latch; reading `$2007` advances the VRAM address; reading `$4016`/`$4017` shifts controller state. A read is therefore not a pure function of the address.
- The PPU runs at 3 dots per CPU cycle, and the two must stay in sync for games to work.
- Real hardware does everything in parallel on shared clocks. An emulator has to serialize it somehow, and *how* is the central design question.

## Decisions

### D1. Single-threaded, synchronous, deterministic

The emulator is one loop on one thread. No `async`, no threads in the core. Frontend concerns (window, audio device) may use threads at the edges, but the emulated machine itself is stepped by a single caller.

- **Why**: Emulation correctness depends on exact ordering of CPU, PPU, and APU events. Determinism makes bugs reproducible and tests meaningful.
- **Rejected**: `async`/threads per component. Synchronizing them to cycle granularity costs more than the parallelism buys, and makes ordering non-deterministic.
- **Consequence**: Performance is bounded by one core. This is fine; a well-written NES core runs many times faster than real time on modern hardware.

### D2. `Bus` is a trait with `&mut self` for both `read` and `write`

```rust
pub trait Bus {
    fn read(&mut self, address: u16) -> u8;
    fn write(&mut self, address: u16, value: u8);
}
```

- **Why `&mut self` on `read`**: reads mutate hardware state (see Context). Declaring `read` as `&self` would force every implementer to hide mutation behind `RefCell`/`Cell`, trading compile-time checks for runtime panics.
- **Why a trait at all**: the CPU can be tested against a trivial flat 64 KiB RAM (`MockBus`) with no cartridge, PPU, or APU, and the real system bus can be developed independently.
- **Rejected**: `&self` + interior mutability (the current stub). It works, but spreads `RefCell` through every bus, and `borrow_mut` conflicts become runtime panics rather than compile errors.
- **Rejected**: a concrete `struct Bus` with no trait. Simpler, but the CPU could then only be tested with a full system attached.
- **Consequence**: the existing `Bus` trait and `MockBus` in the repo must change (`&self` becomes `&mut self`; the `RefCell` can go). Tests that hold a bus must declare it `mut`.

### D3. The CPU does not own the bus; the bus is passed into each call

```rust
impl Cpu {
    pub fn step(&mut self, bus: &mut impl Bus) -> u8 { /* ... */ }
}
```

`Cpu` holds only registers and CPU-internal state. A higher-level `Nes`/`System` struct owns the CPU and the bus and drives both.

- **Why**: the system must also tick the PPU and APU and handle DMA, so it needs access to the bus regardless of what the CPU is doing. If the CPU owned the bus, the system would have to reach through the CPU. Passing the bus per call keeps ownership a simple tree and avoids lifetimes and `Rc<RefCell<_>>`.
- **Rejected**: `Cpu<B: Bus>` owning its bus. Pleasant at first, awkward once the PPU needs to see the same memory or the system needs to inspect the bus between instructions.
- **Rejected**: `Cpu<'a>` holding `&'a mut dyn Bus`. Ties the CPU's lifetime to the bus and makes the system struct self-referential.
- **Consequence**: every CPU method that touches memory takes a `bus` parameter. Slightly noisier signatures, in exchange for no shared ownership.

### D4. Instruction-stepped timing, with the cycle cost returned to the caller

`step()` executes one whole instruction and returns the number of CPU cycles it consumed (including page-cross and branch penalties). The system then advances the PPU by 3 × that many dots, and the APU accordingly.

- **Why**: this is by far the simplest model that can run commercial games, and it makes cycle counts directly testable ("`LDA #$05` returns 2").
- **Rejected for now**: cycle-stepped CPU (a state machine that does one bus access per tick). It is the most accurate, and it models dummy reads/writes, mid-instruction PPU interactions, and exact DMA stalls. It is also a much larger and harder first implementation.
- **Consequence / known limitation**: within one instruction, the PPU does not advance between bus accesses, and the dummy reads that real hardware performs (which can trigger side effects) are not modeled. A handful of timing-sensitive games and test ROMs will fail. If that matters later, the cycle-stepped design can be introduced behind the same `step()` boundary; the instruction semantics, flags, and addressing logic carry over.

### D5. Status register is a `u8` with named bit masks

```rust
const CARRY: u8 = 1 << 0;
const ZERO: u8 = 1 << 1;
// ... INTERRUPT_DISABLE, DECIMAL, (BREAK, UNUSED), OVERFLOW, NEGATIVE
```

with small helpers to get/set/clear a flag and set Z/N from a result.

- **Why**: it matches the hardware byte exactly, so `PHP`, `PLP`, `BRK`, and interrupts are a direct byte copy to/from the stack.
- **Break and bit 5 are not physical flags on the chip.** Our representation: bit 4 (B) is never stored in `status`, and bit 5 is stored as a constant 1 (so `status` is `$24` at power-on and matches the P column of the `nestest` log). The pushed copy is built at push time: `PHP` and `BRK` push with B=1, IRQ and NMI push with B=0, and bit 5 is always pushed as 1. On `PLP`/`RTI`, bit 4 of the pulled byte is dropped and bit 5 is forced to 1. The push/pull code is where this is handled.
- **Rejected**: a struct of nine `bool`s. Easy to read, but converting to and from a byte on every push/pull is boilerplate that invites bugs.
- **Rejected for now**: the `bitflags` crate. A reasonable choice that would remove the helper code. We defer it to keep the core dependency-free and because hand-rolling the masks is instructive. Swapping it in later is a local change.
- **Consequence**: flag logic is bit manipulation; helpers keep it from being scattered across instructions.

### D6. Decimal mode is not implemented

The D flag can be set and cleared (`SED`/`CLD`) and is pushed/pulled like any other bit, but `ADC` and `SBC` always use binary arithmetic. This matches the 2A03.

- **Consequence**: general-purpose 6502 test suites that exercise BCD will report failures on those cases; we choose the NES-correct behavior over the generic one.

### D7. Table-driven decode

A 256-entry static table maps each opcode to its mnemonic, addressing mode, base cycle cost, and whether a page-cross penalty applies. `step()` fetches an opcode, looks it up, resolves the operand address via the addressing mode, then dispatches to the instruction implementation.

- **Why**: addressing mode and instruction are orthogonal on the 6502, so separating them avoids writing `LDA` eleven times. The table doubles as the source of truth for cycle counts and is easy to check against published opcode references.
- **Rejected**: one giant `match` on the opcode byte with the mode logic inlined. Fewer concepts upfront, but duplicates addressing logic across arms and buries timing data.
- **Consequence**: the table must be filled in carefully, 256 entries, including unofficial opcodes (see D8). Tests should cross-check it.

### D8. Official opcodes first, unofficial opcodes before declaring the CPU done

The 151 official opcodes come first. The unofficial ("illegal") opcodes are a later task, because the standard validation ROM (`nestest`) exercises them and a few commercial games use them. Unimplemented opcodes must fail loudly (panic with the opcode and `pc`) rather than silently doing nothing.

### D9. Validation strategy

1. Unit tests per function against a flat-RAM `MockBus` (registers, flags, each addressing mode, each instruction, cycles).
2. **`nestest`**: run the community test ROM and diff our per-instruction trace (pc, registers, status, cycle count) against its known-good log. This is the main correctness gate for the CPU.
3. Later, additional suites (e.g. Blargg's CPU/interrupt tests) once the full system runs.

- **Rejected**: relying only on hand-written unit tests. They only check what we already thought of.

### D10. Module layout

```
src/
  main.rs
  bus.rs                   Bus trait; later the real system bus (RAM, mirroring, device routing)
  cpu.rs                   Cpu struct, flags, reset, step, stack and fetch helpers
  cpu/addressing.rs        AddressingMode and the `impl Cpu` that resolves operand addresses
  cpu/instruction_set.rs   (Phase 2) opcode table and instruction implementations
```

Later ADRs will add `ppu/`, `apu/`, `cartridge/`, and a frontend. The ADR does not pre-commit to their internals.

- **Module style**: a module `foo` is a file `src/foo.rs`, with its children in `src/foo/`. We do not use `foo/mod.rs` (the older style), so editor tabs and search results show distinct file names. A module cannot use both styles at once.
- **One `impl Cpu` per concern**: `Cpu` is defined in `cpu.rs`, and child modules add their own `impl Cpu` blocks. Children can read the parent's private fields, so no field needs wider visibility. A sibling module could not.
- **Status**: `src/cpu.rs` and `src/cpu/addressing.rs` follow this layout. `src/bus/mod.rs` has not been renamed to `src/bus.rs` yet.

### D11. No dependencies in the core

The CPU and bus use only `std`. Frontend crates (window, pixels, audio) are decided in a later ADR and live outside the core so the core stays testable headless.

### D12. Dispatch by `match` on a mnemonic enum, one method per instruction

Refines D7. `step()` looks up the opcode in the table, resolves the operand address from the addressing mode, then does `match mnemonic { ... }`. Each arm is a one-line call to a method (`Mnemonic::LDA => self.lda(bus, operand)`). Instruction logic lives in those methods, grouped by kind (loads, arithmetic, ...) and tested one at a time.

- **Why**: the `match` is only a dispatch list, so it stays readable. The compiler also rejects a missing arm when a mnemonic is added, so an unhandled instruction can't slip through silently.
- **Rejected**: a table of function pointers. `Bus` is used as `impl Bus` (D2/D3), which is generic, so a function pointer type would have to be generic over the bus too. That makes the table a per-bus-type value rather than a `static`. The alternative, `&mut dyn Bus`, would add a virtual call to every memory access and reverse D2/D3.
- **Consequence**: if the single `match` grows too large, it can be split by instruction group (`execute_load`, `execute_arith`, ...) without changing the table.

## Consequences

**Positive**
- The CPU is testable alone, deterministically, with no mocks beyond a 64 KiB array.
- Ownership is a plain tree (system owns CPU and bus), with no `Rc`, `RefCell`, or lifetimes in the core.
- Cycle counts are explicit and checkable per instruction.

**Negative**
- Instruction-level timing will not satisfy the most timing-sensitive software (see D4); the upgrade path exists but is real work.
- Passing `bus` everywhere is verbose.
- The `Bus` trait has to be changed from the current stub (D2).

## Open questions (to resolve in later ADRs)

- How the system bus routes addresses to PPU/APU/cartridge and how the PPU and APU are ticked alongside the CPU.
- How NMI and IRQ lines are signaled from the PPU/APU/mappers to the CPU. The CPU will expose pending-interrupt state; the exact interface is decided with the PPU.
- How OAM DMA (`$4014`) stalls the CPU (513/514 cycles).
- Mapper abstraction (likely a trait object), iNES header parsing, and PRG-RAM/battery saves.
- Frontend and audio crates, and frame pacing.

## References

- NESdev Wiki: https://www.nesdev.org/wiki/ (CPU, CPU status flag behavior, CPU interrupts, CPU memory map, CPU addressing modes, Emulator tests)
- `nestest` ROM and log, linked from the NESdev Wiki "Emulator tests" page
