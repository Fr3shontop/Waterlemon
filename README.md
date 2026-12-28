# Waterlemon

Waterlemon to niezależny silnik serwera dla Minecraft: Java Edition 26.3, pisany od podstaw w języku Rust. Docelowo ma wiernie odtwarzać mechaniki vanilla i udostępniać własne API pluginów uruchamianych w piaskownicy WebAssembly.

> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.

## Status

Projekt jest na etapie fundamentów. **Nie ma jeszcze kodu serwera i nie można się z nim połączyć żadnym klientem.** Postęp opisuje [TASK.md](TASK.md).

| Element | Wartość |
| --- | --- |
| Wersja docelowa | Minecraft: Java Edition 26.3 |
| Numer protokołu | 777 |
| Wersja danych świata (DataVersion) | 5023 |
| Obsługiwane wersje klienta | żadna, do czasu potwierdzenia testami |

Pochodzenie tych liczb opisuje dokument [Źródła danych](docs/protocol/data-sources.md).

Bedrock Edition oraz zgodność z Bukkit, Spigot, Paper, Fabric i Forge są poza zakresem pierwszych etapów.

## Uruchomienie

Nie ma jeszcze czego uruchomić. Binarka `waterlemon` powstanie w Etapie 1 i wtedy trafi tu instrukcja jej budowania oraz konfiguracji. Do pracy nad projektem potrzebny będzie stabilny [Rust](https://rustup.rs/).

## Dokumentacja

- [Architektura](docs/architecture/overview.md)
- [Źródła danych dla 26.3](docs/protocol/data-sources.md)
- [Decyzje architektoniczne](docs/decisions/README.md)
- [Roadmapa](TASK.md)
- [Zasady pracy w repozytorium](CLAUDE.md)

## Licencja

Kod jest dostępny na licencji [GNU GPL w wersji 3](LICENSE) (`GPL-3.0-only`). Uzasadnienie i skutki dla pluginów opisuje [ADR 0003](docs/decisions/0003-licencja.md).

Licencja nie obejmuje plików Mojang. Repozytorium ich nie zawiera.
