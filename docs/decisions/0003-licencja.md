# 0003: Licencja

- Status: przyjęta
- Data: 2026-12-28

## Kontekst

Repozytorium jest publiczne. Rozważano MIT OR Apache-2.0, MPL-2.0 i GPL-3.0. Licencje planowanych zależności sprawdzono poleceniem `cargo info`:

| Zależność | Licencja |
| --- | --- |
| `tokio`, `tracing`, `tracing-subscriber` | MIT |
| `serde`, `toml`, `thiserror`, `anyhow`, `proptest` | MIT OR Apache-2.0 |
| `wasmtime` | Apache-2.0 WITH LLVM-exception |
| `wit-bindgen` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |

Wszystkich można używać w programie na GPL-3.0. Zależności pośrednich nie sprawdzano, bo nie ma jeszcze `Cargo.lock`.

## Decyzja

Kod serwera jest na licencji **GPL-3.0-only**. Przyrostek „only” oznacza dokładnie wersję 3, bez automatycznej zgody na przyszłe wersje GPL.

## Konsekwencje

- Kto rozpowszechnia zmieniony serwer, musi udostępnić jego kod na tej samej licencji. Samo uruchamianie serwera, także publicznego, tego nie wymaga.
- Nie można dodawać zależności niezgodnych z GPL-3.0.
- Pumpkin ma tę samą licencję, ale zasada z [CLAUDE.md](../../CLAUDE.md) pozostaje: nie kopiujemy jego kodu.
- Treść minecraft.wiki jest na licencji CC BY-NC-SA 3.0, więc linkujemy do niej zamiast ją kopiować.

## Do rozstrzygnięcia przed publikacją API pluginów

GPL może rodzić pytanie, czy plugin musi być na tej samej licencji. Zanim powstanie `plugin-api`, osobny ADR ma ustalić licencję SDK i kontraktu WIT oraz ewentualny wyjątek dla pluginów. Do tego czasu nie obiecujemy autorom pluginów dowolnej licencji.
