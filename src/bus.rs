/// Bus is a type that implements read/write behavior for a 16-bit
/// addressable memory bus.
pub trait Bus {
    /// Read an 8-bit value from memory given a 16-bit address.
    fn read(&mut self, address: u16) -> u8;

    /// Write an 8-bit value to memory given a 16-bit address.
    fn write(&mut self, address: u16, value: u8);
}
