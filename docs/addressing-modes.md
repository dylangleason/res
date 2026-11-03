# Addressing Modes: Worked Examples

An addressing mode tells the CPU where an instruction's operand is. The result is the **effective address (EA)**: the address the instruction reads from or writes to.

Each example below shows the starting registers, the memory involved, and the steps that lead to the EA. In every example the opcode is at `$8000`, so after the opcode is fetched `PC` is `$8001`, the first operand byte. All numbers are hex. The cycle counts are for the instruction shown. Other instructions with the same mode can differ (for example, stores never skip the extra cycle).

Overview of the modes is in the table in [cpu.md](cpu.md#addressing-modes). Per-mode diagrams are in `diagrams/addressing-*.mermaid.svg`.

## Reading the examples

- `$8001` means the memory address `0x8001`.
- A `u8` operation wraps at `$FF`. For example, `$FF + $02 = $01` in 8 bits.
- "Low byte" and "high byte" refer to the 6502's little-endian addresses: the low byte is stored first, at the lower address.

---

## Implied

`CLC` (`$18`). 1 byte, 2 cycles.

No operand. The instruction acts on the CPU itself.

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$18` | opcode |

Steps:
1. Fetch `$18`. `PC` becomes `$8001`.
2. Clear the carry flag.

There is no EA.

## Accumulator

`ASL A` (`$0A`). 1 byte, 2 cycles.

The operand is the `A` register. No memory is accessed for the operand.

Registers: `A = $41`

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$0A` | opcode |

Steps:
1. Fetch `$0A`. `PC` becomes `$8001`.
2. Shift `A` left: `$41` becomes `$82`.

There is no EA.

## Immediate

`LDA #$05` (`$A9`). 2 bytes, 2 cycles.

The operand byte is the value itself.

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$A9` | opcode |
| `$8001` | `$05` | operand, and the value |

Steps:
1. Fetch the opcode. `PC` becomes `$8001`.
2. The EA is `$8001`, the address of the operand byte itself.
3. Fetch the operand. `PC` becomes `$8002`.
4. `A` loads `$05`.

## Zero Page

`LDA $42` (`$A5`). 2 bytes, 3 cycles.

The operand byte is an address in page 0 (`$0000-$00FF`).

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$A5` | opcode |
| `$8001` | `$42` | operand |
| `$0042` | `$7F` | the data |

Steps:
1. Fetch the operand `$42`. `PC` becomes `$8002`.
2. The EA is `$0042`.
3. `A` loads the value at `$0042`, which is `$7F`.

## Zero Page,X

`LDA $80,X` (`$B5`). 2 bytes, 4 cycles.

The operand byte plus `X`, as an 8-bit add. The result stays in page 0.

Registers: `X = $0F`

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$B5` | opcode |
| `$8001` | `$80` | operand |
| `$008F` | `$2A` | the data |

Steps:
1. Fetch the operand `$80`. `PC` becomes `$8002`.
2. Add `X` as a `u8`: `$80 + $0F = $8F`.
3. The EA is `$008F`.
4. `A` loads `$2A`.

**Wrap:** with operand `$FF` and `X = $02`, the sum wraps to `$01`, so the EA is `$0001`, never `$0101`.

## Zero Page,Y

`LDX $80,Y` (`$B6`). 2 bytes, 4 cycles.

Same as Zero Page,X but with `Y`. Only `LDX` and `STX` use this mode.

Registers: `Y = $0F`

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$B6` | opcode |
| `$8001` | `$80` | operand |
| `$008F` | `$2A` | the data |

Steps:
1. Fetch the operand `$80`. `PC` becomes `$8002`.
2. Add `Y` as a `u8`: `$80 + $0F = $8F`.
3. The EA is `$008F`.
4. `X` loads `$2A`.

**Wrap:** same as Zero Page,X, within page 0.

## Absolute

`LDA $1234` (`$AD`). 3 bytes, 4 cycles.

The two operand bytes are the full 16-bit address, low byte first.

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$AD` | opcode |
| `$8001` | `$34` | operand, low byte |
| `$8002` | `$12` | operand, high byte |
| `$1234` | `$5C` | the data |

Steps:
1. Fetch the low byte `$34`, then the high byte `$12`. `PC` becomes `$8003`.
2. The EA is high byte then low byte: `$1234`.
3. `A` loads `$5C`.

## Absolute,X

`LDA $12F0,X` (`$BD`). 3 bytes, 4 cycles, +1 if a page is crossed.

The 16-bit base address plus `X`.

Registers: `X = $20`

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$BD` | opcode |
| `$8001` | `$F0` | operand, low byte |
| `$8002` | `$12` | operand, high byte |
| `$1310` | `$8B` | the data |

Steps:
1. Fetch the low and high bytes. `PC` becomes `$8003`. The base is `$12F0`.
2. Add `X` as a `u16`: `$12F0 + $20 = $1310`. This is the EA.
3. The high byte changed (`$12` to `$13`), so a page was crossed: +1 cycle for reads.
4. `A` loads `$8B`.

**No cross:** with `X = $05`, the EA is `$12F5`. The high byte stays `$12`, so no extra cycle.

**Wrap:** the sum wraps at `$FFFF`. Base `$FFFF` with `X = $01` gives `$0000`.

## Absolute,Y

`LDA $12F0,Y` (`$B9`). 3 bytes, 4 cycles, +1 if a page is crossed.

Same as Absolute,X but with `Y`.

Registers: `Y = $20`

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$B9` | opcode |
| `$8001` | `$F0` | operand, low byte |
| `$8002` | `$12` | operand, high byte |
| `$1310` | `$8B` | the data |

Steps:
1. Fetch the low and high bytes. `PC` becomes `$8003`. The base is `$12F0`.
2. Add `Y` as a `u16`: `$12F0 + $20 = $1310`. This is the EA.
3. The high byte changed, so +1 cycle for reads.
4. `A` loads `$8B`.

## Indirect

`JMP ($02FF)` (`$6C`). 3 bytes, 5 cycles.

Only `JMP` uses this mode. The operand is the address of a pointer. The EA is the 16-bit value stored at the pointer.

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$6C` | opcode |
| `$8001` | `$FF` | operand, low byte |
| `$8002` | `$02` | operand, high byte |
| `$02FF` | `$34` | pointer low byte |
| `$0200` | `$12` | pointer high byte (see the bug below) |
| `$0300` | `$99` | not used |

Steps:
1. Fetch the operand: the pointer is at `$02FF`. `PC` becomes `$8003`.
2. Read the target's low byte from `$02FF`: `$34`.
3. Read the target's high byte from `$0200`: `$12`.
4. The EA is `$1234`, and `PC` is set to it.

**Hardware bug:** when the pointer's low byte is `$FF`, the CPU doesn't carry into the high byte of the pointer address. The high byte is read from the start of the same page (`$0200`), not from `$0300`. Programs on real hardware depend on this.

## Indexed Indirect: `(zp,X)`

`LDA ($20,X)` (`$A1`). 2 bytes, 6 cycles.

Add `X` to the operand first, then use the result as the location of a pointer in page 0. The EA is the 16-bit value stored there.

Registers: `X = $04`

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$A1` | opcode |
| `$8001` | `$20` | operand |
| `$0024` | `$74` | pointer low byte |
| `$0025` | `$31` | pointer high byte |
| `$3174` | `$E1` | the data |

Steps:
1. Fetch the operand `$20`. `PC` becomes `$8002`.
2. Add `X` as a `u8`: `$20 + $04 = $24`. This is the pointer location.
3. Read the low byte from `$0024`: `$74`.
4. Read the high byte from `$0025`: `$31`.
5. The EA is `$3174`.
6. `A` loads `$E1`.

**Wrap, twice:** the pointer location wraps within page 0 (operand `$FF`, `X = $02` gives `$0001`). The high byte's address also wraps within page 0: a pointer at `$00FF` takes its high byte from `$0000`, not `$0100`.

## Indirect Indexed: `(zp),Y`

`LDA ($20),Y` (`$B1`). 2 bytes, 5 cycles, +1 if a page is crossed.

The operand is the location of a pointer in page 0. Read the 16-bit base address from there, then add `Y`.

Registers: `Y = $20`

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$B1` | opcode |
| `$8001` | `$20` | operand |
| `$0020` | `$F0` | pointer low byte |
| `$0021` | `$12` | pointer high byte |
| `$1310` | `$8B` | the data |

Steps:
1. Fetch the operand `$20`. `PC` becomes `$8002`.
2. The pointer is at `$0020`. Read the low byte `$F0` and the high byte (from `$0021`) `$12`. The base is `$12F0`.
3. Add `Y` as a `u16`: `$12F0 + $20 = $1310`. This is the EA.
4. The high byte changed, so +1 cycle for reads.
5. `A` loads `$8B`.

**Compare with `(zp,X)`:** there, `X` is added before the lookup. Here, `Y` is added after.

**Wrap:** the pointer's high byte address wraps within page 0, so a pointer at `$00FF` takes its high byte from `$0000`.

## Relative

`BNE` (`$D0`) with offset `$FB`. 2 bytes, 2 cycles.

Only branches use this mode. The operand is a **signed** 8-bit offset, added to the address of the next instruction.

| Address | Value | Role |
| --- | --- | --- |
| `$8000` | `$D0` | opcode |
| `$8001` | `$FB` | offset, as a signed byte: `-5` |
| `$8002` | | next instruction |

Steps:
1. Fetch the offset `$FB`. `PC` becomes `$8002`.
2. Read it as signed: `$FB` is `-5`.
3. If the branch is taken, the target is `$8002 + (-5) = $7FFD`.
4. If not taken, execution continues at `$8002`.

**Cycles:** not taken is 2. Taken adds 1. If the target is on a different page than `$8002`, it adds 1 more.

**Forward example:** offset `$05` gives the target `$8002 + 5 = $8007`.
