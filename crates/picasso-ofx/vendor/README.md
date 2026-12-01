# OpenFX ABI reference

`include/*.h` and `LICENSE.md` are from AcademySoftwareFoundation/openfx commit
`4249fe1b590a7e65caf4b1e4693b6b53220703f5` (BSD-3-Clause).

The core header is used by the binary-inventory fixture. The image-effect,
property, parameter, memory, multithread, message and interact headers provide
the official ABI declarations and transitive includes for the CPU host and its
reference filter. Vendoring a header does not mean its suite is implemented.

Only Property V1, Parameter V1, ImageEffect V1 and Memory V1 are supplied by the
CPU host. The original C reference filter is in tests/cpu_filter.c.
