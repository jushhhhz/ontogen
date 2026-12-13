# Ontogen AI — Ring 2 Colab LoRA Lab (`M4`/`M5`)

Isolated post-`v1.0` weight-consolidation R&D track (`SDD §2` & `§6`), using Google Colab GPU (`L4`/`T4`) instead of local Zen+ CPU.

1. **Upload & Train on Colab:** Open `ontogen_ring2_colab_lora.ipynb` in Google Colab (L4 or T4 GPU), upload `train_disjoint.jsonl` (`120` balanced examples, `0` overlap with `48/30`), run all cells (~5–15 min, `< 2` Compute Units), and download the exported `Q4_K_M` `.gguf`.
2. **Disconnect Colab Runtime:** `Runtime -> Disconnect and delete runtime` immediately after downloading.
3. **Qualify Locally (`--no-memory`):**
   ```powershell
   py -3 qualify_trained_gguf.py --trained-gguf "C:\path\to\your-trained-q4_k_m.gguf"
   ```
   A trained GGUF is promoted **only** if it beats frozen `1.5B` (`--no-memory`) at `b >= 6, c = 0, p < 0.05`, `0` false `"supported"`, and `<= 2.2 GB` peak RSS.
