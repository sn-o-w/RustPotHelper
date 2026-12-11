# RustPotHelper

A drop-in replacement for Morphe's [PotHelper](https://github.com/MorpheApp/PotHelper) in which
everything that does real work is written in Rust. It runs offline and has no internet permission.

It keeps the package name (`app.morphe.pot.helper`), the provider authority and the service action
of the original, so Morphe builds find it without changes.

## How it is put together

| Part | Language | What it does |
|------|----------|--------------|
| `rust/src/token.rs` | Rust | Replaces `libpot.so` and `PoTokenServiceImpl`: builds the descriptor, encrypts it (AES-128-GCM) and wraps it in the `PoTokenResult` protobuf |
| `rust/src/safeparcel.rs` | Rust | SafeParcel encoders (`Status`, `ConnectionInfo`, `PoToken`) and the `GetServiceRequest` reader |
| `rust/src/binder.rs` | Rust | The GMS binder protocol (`IGmsServiceBroker`, `IPoTokensService`, the client callbacks), independent of JNI |
| `rust/src/android.rs`, `jni_raw.rs` | Rust | The JNI glue, on a 20 function raw JNI binding (no JNI crate) |
| `app/.../NativeBinder.java` | Java | 20 lines: an `android.os.Binder` that forwards `onTransact` to Rust |
| `app/.../PoTokenService.java`, `chimera/ServiceProvider.java`, `MainActivity.java` | Java | Android only accepts services, providers and activities as Java classes; these are thin shells |

Java cannot be removed completely: a manifest component must be a class in a DEX file. What is left
is the smallest set of shells, with no business logic, no AIDL and no third party libraries.

## Lean build

On Android the library is built `no_std`: no Rust standard library, no JNI crate, a libc based
allocator (`rust/src/runtime.rs`). Measured on a desktop host (x86_64), the same code is:

| Build | Size |
|-------|------|
| `std` (`--no-default-features`) | 354 KB |
| lean (`no_std`, raw JNI, the default) | 54 KB |

A token costs a few microseconds of CPU; the rest of the time the process is idle.

The callback parcels are written in bulk: the SafeParcel words go into one `byte[]` and reach the
outgoing parcel through `Parcel.unmarshall` and `Parcel.appendFrom`. One `writeInt` per word would
cost a native to Java round trip each, 70 to 260 of them per token; now a token transaction makes
about 16 calls into Java whatever its size (`rust/tests/fake_jvm.rs` checks this). On arm64 the
AES-GCM code uses the ARMv8 crypto instructions when the CPU has them (`rust/.cargo/config.toml`).
`ServiceProvider` builds the service intent directly instead of asking the PackageManager, which
saves an IPC to `system_server` on every bind.

If the lean build ever fails to link with some NDK, the CI workflow falls back to the `std`
variant by itself (`cargo ndk ... build --no-default-features`).

## Compatibility with the original

`libpot.so` was reverse engineered and its logic reproduced byte for byte. The proof is in the tests:

* `tools/emulate_libpot.py` runs the **original** x86_64 `libpot.so` in an emulator (Unicorn) with a
  fake `JNIEnv`.
* `tools/gen_test_vectors.py` feeds it deterministic requests and also runs the **original** Java
  classes (`ProtoWriter`, `KeySet`, `PoTokenResult`, the same AES/GCM construction) on a JVM with a
  fixed IV.
* `rust/tests/compat.rs` checks that the Rust output equals both, for requests from 0 to 2000 bytes.

More tests cover the Android side without a device:

* `rust/src/binder.rs` tests the protocol on an in-memory parcel, including a round trip in which
  the token handed to the client is decrypted with the embedded key.
* `rust/tests/fake_jvm.rs` runs the real JNI glue against a fake VM built on the official
  `jni-sys` function table. Like CheckJNI, it fails when a JNI call is made with an exception
  pending, and it checks that every parcel is recycled and that exceptions are re-thrown.
* `rust/tests/jni_layout.rs` checks the hand-written JNI table indices against `jni-sys`.

Run everything with `cargo test` inside `rust/`.

## Build

CI (`.github/workflows/build.yml`) tests the Rust core, builds the four ABIs with `cargo-ndk`,
and produces `RustPotHelper-universal.apk`. To sign with your own key add the secrets
`KEYSTORE_B64`, `KEYSTORE_PASSWORD`, `KEYSTORE_ENTRY_ALIAS` and `KEYSTORE_ENTRY_PASSWORD`;
without them the APK is debug-signed so that it installs anyway.

Locally you need Rust (see `rust/rust-toolchain.toml`), `cargo-ndk`, the Android NDK and JDK 25:

```
./gradlew assembleRelease      # builds the Rust core too
```

## Installing over PotHelper

Android refuses to update an app that was signed with a different key, so uninstall the original
PotHelper first. The same goes for builds signed with the throw-away debug key of a CI run: set
the keystore secrets once, so that every later build installs over the previous one.

## License

Apache License 2.0, see `LICENSE` and `NOTICE`. The embedded constants come from the original native
library, whose source is not published; check with the PotHelper authors if you plan to redistribute.
