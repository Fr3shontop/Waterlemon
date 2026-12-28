# Waterlemon

Waterlemon to niezależny silnik serwera dla Minecraft: Java Edition 26.3, pisany od podstaw w języku Rust. Docelowo ma wiernie odtwarzać mechaniki vanilla i udostępniać własne API pluginów uruchamianych w piaskownicy WebAssembly.

> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.

## Status

Projekt jest na wczesnym etapie. Binarka `waterlemon` wczytuje i sprawdza konfigurację oraz zapisuje log startowy. **Nie przyjmuje jeszcze połączeń, więc nie połączy się z nią żaden klient.** Postęp opisuje [TASK.md](TASK.md).

| Element | Wartość |
| --- | --- |
| Wersja docelowa | Minecraft: Java Edition 26.3 |
| Numer protokołu | 777 |
| Wersja danych świata (DataVersion) | 5023 |
| Obsługiwane wersje klienta | żadna, do czasu potwierdzenia testami |

Pochodzenie tych liczb opisuje dokument [Źródła danych](docs/protocol/data-sources.md).

Bedrock Edition oraz zgodność z Bukkit, Spigot, Paper, Fabric i Forge są poza zakresem pierwszych etapów.

## Uruchomienie

Potrzebny jest aktualny stabilny [Rust](https://rustup.rs/). W katalogu repozytorium wpisz:

```text
cargo run
```

Serwer wczytuje `server.toml` z bieżącego katalogu, zapisuje log startowy i kończy pracę, bo warstwa sieciowa powstanie dopiero w Etapie 2. Inny plik wskazuje opcja `--config`, a pełną listę opcji pokazuje `--help`:

```text
cargo run -- --config inny.toml
cargo run -- --help
```

Ustawienia i ich wartości domyślne opisuje przykładowy [server.toml](server.toml). Błędna konfiguracja zatrzymuje uruchamianie: komunikat podaje linię i powód, a kod wyjścia to 1.

## Dokumentacja

- [Architektura](docs/architecture/overview.md)
- [Źródła danych dla 26.3](docs/protocol/data-sources.md)
- [Decyzje architektoniczne](docs/decisions/README.md)
- [Roadmapa](TASK.md)
- [Zasady pracy w repozytorium](CLAUDE.md)

## Licencja

Kod jest dostępny na licencji [GNU GPL w wersji 3](LICENSE) (`GPL-3.0-only`). Uzasadnienie i skutki dla pluginów opisuje [ADR 0003](docs/decisions/0003-licencja.md).

Licencja nie obejmuje plików Mojang. Repozytorium ich nie zawiera.
