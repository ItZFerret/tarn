# Layout probe

`probe.cpp` is a small C++ program that includes the real AMD FidelityFX SDK 2.4.0
headers and prints what `src/sys.rs` has to match: the size, alignment, field
offsets and field types of every mirrored structure, the value of every mirrored
constant and descriptor type id, and the results of the headers' inline helpers
(`ffxApiGetSurfaceFormatDX12`, `ffxApiGetResourceDX12`, `ffxConvertToMatrix4x4`
and the id and version macros).

`tests/layout.rs` is the unmodified output of `probe.exe --rust`. Never edit it by
hand: when the SDK is updated or a structure is added to `sys.rs`, add the
structure to `probe.cpp`, rebuild, and regenerate the test.

## Rebuild and regenerate

Needs the MSVC C++ toolchain and the SDK (the folder that contains `Kits`). Build
outputs go to a temporary folder, not into the repository. From a `cmd` prompt in
the repository root:

```bat
call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
set SDK=%FSR_SDK_DIR%\Kits\FidelityFX
set OUT=%TEMP%\tarn_fsr_probe
mkdir "%OUT%"
cl /nologo /std:c++17 /EHsc /W3 ^
  /I "%SDK%\api\include" /I "%SDK%\upscalers\include" /I "%SDK%\framegeneration\include" ^
  /I "%SDK%\denoisers\include" /I "%SDK%\radiancecache\include" ^
  /Fo"%OUT%\\" /Fe"%OUT%\probe.exe" crates\tarn_fsr\probe\probe.cpp
"%OUT%\probe.exe" --rust > crates\tarn_fsr\tests\layout.rs
cargo test -p tarn_fsr
```

`probe.exe` without arguments prints the same facts one per line
(`struct <name> size <n> align <n>`, `field <struct>.<field> offset <n> size <n> type <t>`,
`const <name> <type> <value>`, `desctype <struct> <id>`, ...), which is handy for
diffing two SDK versions.

## What the test cannot see

The probe reports a pointer or callback field only as "pointer-sized". The
pointee types, the callback signatures and the signatures of the five API
functions in `sys.rs` are transcribed by hand from the headers.
`tests/loader.rs` exercises them against the real DLLs when `FSR_SDK_DIR` is set.
