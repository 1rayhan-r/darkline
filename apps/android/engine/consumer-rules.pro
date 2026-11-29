# The core binds these by name (RegisterNatives in crates/ffi/src/jni.rs): R8 must not rename or drop them.
-keep class reader.ffi.Native { native <methods>; }
