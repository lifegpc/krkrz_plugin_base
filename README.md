# krkrz_plugin_base

Rust base library and procedural macros for developing plugins for `krkrz` (Kirikiri Z).

## Compiler / ABI Compatibility

> **Warning**
>
> Due to C++ ABI differences, plugins built with `krkrz_plugin_base` **must** be compiled with the same compiler (and compatible toolchain/ABI settings) used to build the host `krkrz` executable. Using a mismatched compiler may cause memory corruption, garbled data, or crashes at runtime.
