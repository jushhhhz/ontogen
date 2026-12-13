# Hardware & Resource Report — Ontogen AI Standalone v1.0

- **Development Host:** ASUS TUF Gaming FX505DT (Windows 11 x64, AMD Ryzen 5 3550H 4C/8T Zen+, AVX2/FMA, no AVX-512/BF16, 16 GB RAM / ~13.9 GB OS-usable).
- **Execution Mode:** CPU-only (`--device none --n-gpu-layers 0 --no-op-offload --threads 4 --cache-type-k q8_0 --cache-type-v q8_0`).
- **Measured Ring 0 (`ontogen.exe`):** `2.98 MB` binary, `<2 ms` (`0.9–1.27 ms`) `?mode=ro` snapshot, `0` `SQLITE_BUSY` under concurrent writes.
- **Measured Ring 1 (`llama-server.exe` + `1.5B Q4_K_M`):** `1,713.9–1,768.3 MB` peak RSS at `2,048` context tokens (well within the `<= 2,200 MB` 8 GB Windows ceiling).
