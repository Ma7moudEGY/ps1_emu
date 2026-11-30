# PS1 Emulator CD-ROM Implementation Roadmap

This plan is based on the current `ps1_emu` repository structure and existing CPU, interconnect, DMA, and interrupt implementations.

## Current integration points

- `src/interconnect.rs`: CD-ROM register mapping is not implemented yet.
- `src/interrupts.rs`: system interrupt controller exists; CD-ROM IRQ2 still needs to be connected.
- `src/dma.rs`: `Port::CdRom` (DMA channel 3) exists, but its transfer path is not implemented.
- `src/main.rs`: the CD-ROM device and disc image need to be created and passed into the emulator.
- `src/gte.rs`: GTE is integrated; this plan focuses on adding the CD-ROM.

## Design principles

1. Implement the device register interface before disc reading.
2. Keep command processing, disc image access, and sector parsing logically separate.
3. Model command/sector latency with a simple cycle countdown initially; improve accuracy later.
4. Get CPU-driven sector reads working before implementing CD-ROM DMA.
5. Add tests and logging at each milestone instead of debugging everything at once.

## Milestone 1 — CD-ROM device and register interface

Start with `src/cdrom.rs`; split it into submodules later if it grows.

The CD-ROM controller uses four byte-wide register ports:

```text
0x1F801800
0x1F801801
0x1F801802
0x1F801803
```

The first port selects the register bank/index. The meanings of the other ports depend on the selected bank, so don't model these as four ordinary 32-bit registers.

Implement:

- `Cdrom::new(...)`
- `read_register(offset)` and `write_register(offset, value)`
- Current register index/bank
- Status register
- Parameter FIFO
- Response FIFO
- Data FIFO
- Interrupt enable and interrupt flags

### Tests

- Write/read the index register.
- Switch banks and verify the selected register.
- Verify FIFO empty/full status bits.
- Verify byte accesses and register side effects.
- Handle unsupported accesses deliberately rather than silently corrupting state.

## Milestone 2 — Command and response system

Implement this lifecycle:

1. CPU writes parameters to the parameter FIFO.
2. CPU writes a command byte.
3. CD-ROM marks the command busy.
4. The command is processed.
5. Response bytes enter the response FIFO.
6. An interrupt cause is set.
7. CPU reads the response.
8. CPU acknowledges the interrupt.
9. The device clears the cause and proceeds.

Start with a small command set:

| Command | Purpose |
|---|---|
| `Getstat` (`0x01`) | Return drive status |
| `Setloc` (`0x02`) | Set target sector location |
| `Init` (`0x0A`) | Initialize drive state |
| `Setmode` (`0x0E`) | Configure sector/data mode |
| `GetlocL` (`0x10`) | Return current sector location/header |

Verify exact command values and response formats against the CD-ROM command reference as you implement each command.

Represent latency with a simple pending-command structure:

```rust
struct PendingCommand {
    command: u8,
    cycles_remaining: u32,
}
```

Add a method such as `sync(&mut self, cycles: u32)`. Don't make every command complete instantly. A countdown is enough initially; hardware-accurate timing can come later.

### Tests

- Parameters are consumed in order.
- Commands produce the expected response.
- Response bytes remain available until read.
- Interrupt cause is set at the correct point.
- Acknowledgement clears the correct cause.
- A second response does not overwrite an unacknowledged response.

## Milestone 3 — Disc image loading

Create a separate disc-image abstraction rather than putting file parsing inside the controller:

```rust
pub struct DiscImage {
    // Track metadata and sector access
}
```

Start with a raw `.bin` image, then add `.cue` parsing to determine track layout and sector format.

Initial scope:

- One data track.
- Raw 2352-byte sectors.
- Mode 2 Form 1 user-data extraction.
- Sector addressing using the required MSF/BCD representation.

CD sectors contain headers and other fields in addition to user data. The user-data offset and size depend on sector mode/form, so don't assume every sector is a plain 2048-byte block.

### Tests

- Load a known image.
- Read selected sectors by sector address.
- Validate sector header fields.
- Verify extracted user-data bytes against expected data.
- Handle invalid addresses and truncated files without unexpected panics.

## Milestone 4 — Sector reading

Connect the command system to the disc image. Implement in this order:

- `Setloc`
- `ReadN`
- `Pause`
- `Stop`
- `GetlocL`

Basic flow:

```text
CPU sends Setloc
        ↓
CPU sends ReadN
        ↓
CD-ROM schedules sector read
        ↓
Sector data becomes available
        ↓
CD-ROM raises data-ready interrupt
        ↓
CPU reads sector data from RDDATA
```

The CD-ROM data register is at `0x1F801802`. Support CPU reads from the data FIFO using access widths expected by the interconnect.

Start with 2048-byte user-data sectors. Add other sector sizes and modes later.

### Tests

- `Setloc` selects the intended sector.
- `ReadN` makes data available after the modeled delay.
- Data FIFO returns bytes in order and advances correctly.
- Reads beyond available data behave as specified.
- Repeated reads advance to the next sector.

## Milestone 5 — CD-ROM IRQ2 integration

The CD-ROM has internal interrupt flags and a mask. An enabled CD-ROM interrupt condition raises PlayStation system interrupt IRQ2.

Implement:

- CD-ROM interrupt status.
- CD-ROM interrupt mask.
- CD-ROM interrupt acknowledgement.
- IRQ2 propagation into `InterruptControl`.

Add CD-ROM interrupt checking to the existing `Interconnect::sync()` flow, alongside vblank, timers, and DMA.

Keep acknowledgement layers separate:

1. Acknowledge/clear the CD-ROM controller's internal interrupt cause.
2. Acknowledge the system-level interrupt controller.

### Tests

- Each supported CD-ROM interrupt cause is set correctly.
- Masking prevents the internal interrupt from propagating.
- Enabling a pending interrupt causes IRQ2 to assert.
- Clearing the CD-ROM cause deasserts its contribution to IRQ2.
- System interrupt acknowledgement does not accidentally clear CD-ROM internal flags.

## Milestone 6 — CD-ROM DMA channel 3

DMA channel 3 is already represented by `Port::CdRom`, but its transfer path is missing.

Implement device-to-RAM transfer:

```text
CD-ROM data FIFO
        ↓
DMA channel 3
        ↓
RAM
```

Initial scope:

- Support the required block-transfer mode.
- Read words from the CD-ROM data FIFO.
- Write them into RAM.
- Complete DMA channel 3.
- Raise DMA completion IRQ when enabled.

The current DMA implementation transfers synchronously when a channel becomes active. CD-ROM data may not be ready at that moment. First get CPU-based sector reads working; then make DMA3 wait for data-ready or be triggered when the FIFO has enough data.

### Tests

- DMA copies expected sector bytes into RAM.
- Transfer size and destination address are correct.
- DMA does not read from an empty CD-ROM FIFO.
- Completion and interrupt flags behave correctly.
- Boundary and partial-block cases are handled.

## Milestone 7 — BIOS communication and boot testing

Use the BIOS to test the device. The first goal is not to boot a commercial game; confirm that the BIOS can:

- Access CD-ROM registers.
- Send commands and parameters.
- Receive responses.
- Handle CD-ROM interrupts.
- Read sector data from the disc.

When the BIOS stalls, log command writes, parameter FIFO writes, response FIFO reads, interrupt cause/mask changes, interrupt acknowledgements, sector scheduling/completion, and data FIFO reads.

A full debugger is not a prerequisite, but these logs will make device debugging much easier.

## Milestone 8 — Compatibility and accuracy improvements

After basic disc reading works, add features incrementally:

- Multiple tracks and `.cue` parsing.
- Additional sector modes/forms.
- `ReadS`.
- Seek commands and seek delay.
- Drive status and error responses.
- More accurate command timing and response sequencing.
- XA audio.
- CD-DA audio.
- Subchannel/Q data.

Don't start with XA or CD-DA audio. Those require additional SPU integration and are a separate large milestone.

## Suggested eventual module layout

Don't create every file at the beginning. Start with `src/cdrom.rs`, then split it when needed:

```text
src/
├── cdrom/
│   ├── mod.rs        # Device state and register interface
│   ├── commands.rs  # Command dispatch and responses
│   ├── disc.rs      # BIN/CUE image handling
│   └── sector.rs    # Sector parsing and data extraction
├── dma.rs
├── interconnect.rs
└── interrupts.rs
```

## Recommended task order

1. Add `Cdrom` to `Interconnect`.
2. Map registers at `0x1F801800..0x1F801803`.
3. Implement index/bank switching and byte-wide registers.
4. Implement parameter and response FIFOs.
5. Implement interrupt flags and acknowledgement.
6. Implement `Getstat` and `Setloc`.
7. Add `DiscImage` with raw BIN sector reading.
8. Implement `ReadN` and the sector data FIFO.
9. Connect CD-ROM IRQ2.
10. Add DMA3 transfer support.
11. Test BIOS communication and sector reads.
12. Expand sector formats and compatibility features.

## First completion targets

1. **Command/response:** send a CD-ROM command, receive its response, and acknowledge its interrupt correctly.
2. **CPU sector read:** load a raw disc image and read one 2048-byte sector through the CPU data FIFO.
3. **DMA sector read:** transfer sector data into RAM through DMA channel 3.

This sequence keeps register access, command handling, disc parsing, interrupts, and DMA from becoming one large debugging problem.

## Hardware reference

Use [PSX-SPX CD-ROM documentation](https://psx-spx.consoledev.net/dev/ps1/cdr/cdromdrive-overview/) as the hardware reference for register banks, commands, response types, interrupt behaviour, and sector formats. Verify exact register semantics and command details against the reference as each feature is implemented.
