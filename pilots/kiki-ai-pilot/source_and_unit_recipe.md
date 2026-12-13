1. Emit exact requested line/sentence counts with zero preamble or header lines.
2. For flashcards, use strictly 3 pipe-delimited fields: `Question | Answer | [S#]`.
3. Include the entity/item name in every question so each card is standalone.
4. Preserve exact source units (`mL per tray`, `cycles`, `minutes`, `UTC`) without abbreviation.
5. Preserve explicit exclusivity qualifiers (`in phase A only`, `in mode B only`, `on test days only`).
6. Retain all negative/unknown qualifiers (`unknown, not zero`, `no changes in scores were measured`).
7. Attach `[E#]` / `[S#]` / `[C#]` source tags to every sentence, card, or bullet.