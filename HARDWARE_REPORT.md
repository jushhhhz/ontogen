# Hardware & Resource Report — Ontogen AI Standalone v1.0.0

- **Development Host:** ASUS TUF Gaming FX505DT (Windows 11 x64, AMD Ryzen 5 3550H 4C/8T Zen+, AVX2/FMA, no AVX-512/BF16, 16 GB RAM / ~13.9 GB OS-usable).
- **Execution Mode:** CPU-only (`--device none --n-gpu-layers 0 --no-op-offload --threads 4 --cache-type-k q8_0 --cache-type-v q8_0`).
- **Measured Ring 0 (`ontogen.exe`):** `3.43 MB` binary, `<2 ms` (`0.9–1.27 ms`) `?mode=ro` snapshot, `0` `SQLITE_BUSY` under concurrent writes.
- **Measured Ring 1 (`llama-server.exe` + `1.5B Q4_K_M`):** `1,713.9–1,838.2 MB` peak RSS (`1,738.0 MB` across full `48/30` ablation) at `2,048` context tokens (well within the `<= 2,200 MB` 8 GB Windows ceiling).
- **4-Arm Fixed-Weight Causal Ablation (`48` Held-Out / `30` Retention):**
  - **Stage 1 (Unregulated Memory: Arm 1 → Arm 3):** `16/48` (`33.3%`) → `31/48` (`64.6%`) pure frozen `1.5B` lift; false `"supported"` reduced `32 → 13`.
  - **Stage 2 (Regulated Envelope v2: Arm 3 → Arm 4):** `31/48` (`64.6%`) → **`46/48` (`95.8%`)** (`b = 30, c = 0`, McNemar `p = 1.8626e-9 < 0.05`, **`0` false `"supported"`**, **`v1_release_pass: true`**); Retention: **`28/30` (`93.3%`, `0` false `"supported"`, `b = 18, c = 0`, `p = 7.63e-6`)**.
