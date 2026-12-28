# TASK.md — Roadmap silnika serwera Minecraft w Rust

> Cel: niezależny serwer Minecraft: Java Edition 26.3, napisany w Rust, z własnym API pluginów.
>
> Zasada: checkbox można zaznaczyć dopiero po spełnieniu kryteriów akceptacji i przejściu testów. Nie oznaczaj całego etapu jako ukończonego, jeśli część zadań nadal jest otwarta.

## Status projektu

- **Nazwa:** Waterlemon, binarka `waterlemon`
- **Licencja:** GPL-3.0-only
- **Język:** Rust stable
- **Wersja docelowa:** Minecraft Java Edition 26.3 (protokół 777)
- **Pierwszy cel:** serwer Java Edition odpowiadający klientowi vanilla
- **Pluginy:** własne API, docelowo WASM + SDK Rust
- **Poza pierwszym zakresem:** Bedrock, Bukkit/Paper/Spigot/Fabric/Forge compatibility

---

## Etap 0 — Brief, źródła i fundamenty

- [x] Ustalić nazwę projektu i nazwę binarki.
- [x] Potwierdzić dokładną wersję Minecraft Java Edition 26.3 i odpowiadający jej numer protokołu.
- [x] Zebrać wiarygodne źródła danych dla 26.3: packet IDs, rejestry, codec types, data components i formaty danych.
- [x] Utworzyć `README.md` z opisem celu, statusu i sposobu uruchomienia.
- [x] Utworzyć `docs/architecture/overview.md`.
- [x] Utworzyć `docs/decisions/` i zapisywać ważne decyzje architektoniczne (ADR).
- [x] Ustalić licencję projektu po analizie zależności i planowanego modelu pluginów.
- [x] Dodać `.gitignore`, podstawowe ustawienia edytora i CI.

**Akceptacja:** repozytorium ma opis projektu, potwierdzoną wersję docelową i źródła danych. Nie ma zgadywania numeru protokołu.

## Etap 1 — Workspace i uruchamianie

- [x] Utworzyć Cargo Workspace.
- [x] Dodać minimalny crate `server` z binarką.
- [x] Dodać crate `config` z konfiguracją TOML.
- [x] Dodać crate `common` na współdzielone typy.
- [x] Dodać obsługę `--help`, `--version` i ścieżki pliku konfiguracyjnego.
- [x] Dodać logowanie przez `tracing`.
- [x] Przygotować przykładowy `server.toml`.
- [x] Dodać walidację konfiguracji i czytelne komunikaty błędów.
- [x] Dodać CI: formatowanie, Clippy i testy.

**Akceptacja:** `cargo run` uruchamia serwer, wczytuje konfigurację, wypisuje log startowy i kończy się czytelnym błędem przy niepoprawnej konfiguracji.

## Etap 2 — Protokół i sieć: Status/Ping

- [ ] Utworzyć crate `protocol`.
- [ ] Utworzyć crate `networking`.
- [ ] Zaimplementować bezpieczny reader/writer dla VarInt.
- [ ] Zaimplementować framing pakietów TCP.
- [ ] Zaimplementować podstawowe typy protokołu wymagane przez handshake/status.
- [ ] Zaimplementować parser Handshake.
- [ ] Zaimplementować przejście do stanu Status.
- [ ] Zaimplementować odpowiedź Status z JSON serwera.
- [ ] Zaimplementować Ping/Pong.
- [ ] Dodać limity rozmiaru pakietu, timeouty i obsługę rozłączeń.
- [ ] Dodać testy dla uciętych i niepoprawnych pakietów.
- [ ] Zweryfikować działanie klientem Minecraft lub niezależnym testerem protokołu.

**Akceptacja:** klient/listing serwerów potrafi pobrać status i ping; błędne pakiety nie powodują panic ani niekontrolowanego zużycia pamięci.

## Etap 3 — Login i sesje graczy

- [ ] Uzupełnić maszynę stanów protokołu zgodnie z 26.3.
- [ ] Zaimplementować wymagane pakiety Login.
- [ ] Zaimplementować szyfrowanie i kompresję, jeśli wymaga ich ścieżka logowania 26.3.
- [ ] Zaimplementować weryfikację sesji online zgodnie z oficjalnym przepływem.
- [ ] Zdefiniować typ `PlayerSession`.
- [ ] Dodać limity połączeń i timeouty logowania.
- [ ] Dodać obsługę poprawnego i błędnego rozłączenia.
- [ ] Nie logować tokenów, shared secret ani danych uwierzytelniających.
- [ ] Dodać testy stanów i błędnych sekwencji pakietów.

**Akceptacja:** klient vanilla przechodzi pełny handshake i login do punktu wejścia w Play/Configuration zgodnego z wersją 26.3. Brak deklaracji pełnego gameplay, jeśli go jeszcze nie ma.

## Etap 4 — Dane wersji i NBT

- [ ] Ustalić w ADR sposób dostarczania danych rejestrów do kodu bez commitowania plików Mojang (ADR 0002).
- [ ] Utworzyć crate `data`.
- [ ] Utworzyć crate `nbt`.
- [ ] Zaimplementować parser i serializer typów NBT.
- [ ] Dodać limity głębokości, długości stringów, list i rozmiaru danych NBT.
- [ ] Dodać testy round-trip dla NBT.
- [ ] Przygotować pipeline generowania rejestrów dla 26.3.
- [ ] Oddzielić wygenerowane dane od ręcznie pisanego kodu.
- [ ] Dokumentować pochodzenie i wersję danych.
- [ ] Dodać walidację unikalności i spójności rejestrów.

**Akceptacja:** NBT przechodzi testy poprawnych i błędnych danych; rejestry odpowiadają potwierdzonej wersji 26.3.

## Etap 5 — Minimalny świat i wejście gracza

- [ ] Utworzyć crate `world`.
- [ ] Zaprojektować typy `BlockPos`, `ChunkPos`, `Chunk`, `BlockState` i `Dimension`.
- [ ] Zaimplementować minimalny świat testowy.
- [ ] Zaimplementować wysyłanie wymaganych pakietów świata i chunków dla 26.3.
- [ ] Zaimplementować spawn gracza.
- [ ] Zaimplementować synchronizację pozycji i podstawowy ruch.
- [ ] Zaimplementować podstawową obsługę czasu świata.
- [ ] Dodać bezpieczne rozłączanie gracza.
- [ ] Zweryfikować wejście klientem vanilla.

**Akceptacja:** gracz może wejść na serwer i zobaczyć minimalny świat bez błędów protokołu. Nie deklaruj generowania terenu, jeśli świat jest tylko testowy.

## Etap 6 — Zapis świata i generowanie chunków

- [ ] Zaimplementować format regionów Anvil zgodnie z wymaganiami wersji.
- [ ] Zaimplementować odczyt i zapis chunków.
- [ ] Dodać bezpieczny zapis atomowy lub równoważny mechanizm ochrony danych.
- [ ] Zaimplementować podstawowy generator terenu.
- [ ] Zaimplementować ładowanie i unload chunków.
- [ ] Dodać kolejki z limitami dla generowania i zapisu.
- [ ] Przenieść kosztowne obliczenia poza krytyczną ścieżkę Tokio.
- [ ] Dodać testy ponownego uruchomienia i trwałości danych.
- [ ] Dodać testy uszkodzonych plików regionów.

**Akceptacja:** świat zapisuje się i wczytuje po restarcie; uszkodzone dane są obsługiwane bez panic i bez cichego nadpisywania całego świata.

## Etap 7 — Tick loop i mechaniki gry

- [ ] Zaprojektować kontrolowany tick loop.
- [ ] Dodać metryki czasu ticka i opóźnień.
- [ ] Zaimplementować podstawowe aktualizacje bloków.
- [ ] Zaimplementować interakcje gracza z blokami.
- [ ] Zaimplementować podstawowe encje.
- [ ] Zaimplementować podstawowe mechaniki ruchu i kolizji.
- [ ] Zaimplementować ekwipunek i synchronizację slotów.
- [ ] Zaimplementować chat.
- [ ] Zaimplementować podstawowe obrażenia i śmierć.
- [ ] Dodać testy regresyjne mechanik.

**Akceptacja:** każda ukończona mechanika ma testy i jest zweryfikowana w kliencie. Nie oznaczaj całej gry jako vanilla-compatible, jeśli brakuje mechanik.

## Etap 8 — Komendy i uprawnienia

- [ ] Utworzyć crate `commands`.
- [ ] Utworzyć crate `permissions`.
- [ ] Zaimplementować dispatcher komend.
- [ ] Zaimplementować argumenty i walidację.
- [ ] Dodać podstawowe komendy administracyjne.
- [ ] Dodać system uprawnień.
- [ ] Dodać tab completion zgodnie z protokołem.
- [ ] Przygotować testy komend i kontroli dostępu.

**Akceptacja:** komendy działają z konsoli i/lub klienta zgodnie z zakresem, a brak uprawnień jest egzekwowany po stronie serwera.

## Etap 9 — Event bus i API pluginów

- [ ] Ustalić w ADR licencję SDK i kontraktu WIT oraz ewentualny wyjątek od GPL dla pluginów (ADR 0003).
- [ ] Utworzyć crate `events`.
- [ ] Zdefiniować typowane zdarzenia serwera.
- [ ] Określić, które zdarzenia mogą być anulowane.
- [ ] Zdefiniować stabilne granice API pluginów.
- [ ] Utworzyć crate `plugin-api`.
- [ ] Zaprojektować wersjonowanie API i politykę kompatybilności.
- [ ] Zdefiniować uprawnienia pluginów.
- [ ] Dodać dokumentację API.
- [ ] Dodać przykładowy plugin pokazujący event i komendę.

**Akceptacja:** przykładowy plugin może zarejestrować komendę i obsłużyć zdarzenie przez publiczne API, bez dostępu do prywatnych struktur serwera.

## Etap 10 — WASM Plugin Runtime

- [ ] Utworzyć crate `plugin-runtime`.
- [ ] Wybrać i przypiąć kompatybilną wersję Wasmtime.
- [ ] Zdefiniować interfejs WIT.
- [ ] Zaimplementować wykrywanie pluginów i manifest.
- [ ] Zaimplementować load/enable/disable/unload.
- [ ] Zaimplementować sandbox i jawne host functions.
- [ ] Dodać limity pamięci i czasu wykonania.
- [ ] Dodać obsługę błędów i izolację awarii pluginu.
- [ ] Dodać kontrolę wersji API.
- [ ] Dodać przykładowy plugin WASM.
- [ ] Dodać testy złośliwych, wadliwych i niekompatybilnych pluginów.

**Akceptacja:** plugin WASM może działać przez udokumentowane API; nie może uzyskać dostępu do nieprzyznanych funkcji hosta ani bez limitu blokować serwera.

## Etap 11 — SDK i doświadczenie developerów

- [ ] Przygotować crate SDK dla pluginów Rust.
- [ ] Przygotować szablon nowego pluginu.
- [ ] Przygotować przykłady: komenda, event, konfiguracja, wiadomość gracza.
- [ ] Przygotować dokumentację budowania pluginu.
- [ ] Przygotować dokumentację manifestu pluginu.
- [ ] Przygotować przykładowy plugin administracyjny.
- [ ] Zapewnić czytelne komunikaty błędów dla developerów.

**Akceptacja:** osoba spoza core teamu może stworzyć, zbudować, zainstalować i uruchomić przykładowy plugin na podstawie dokumentacji.

## Etap 12 — Stabilizacja i wydajność

- [ ] Dodać benchmarki parsera protokołu i NBT.
- [ ] Dodać test obciążeniowy wielu połączeń.
- [ ] Dodać testy długotrwałego działania serwera.
- [ ] Zmierzyć tick time, zużycie pamięci i ruch sieciowy.
- [ ] Dodać fuzzing parserów sieciowych i NBT.
- [ ] Przeprowadzić audyt granic bezpieczeństwa pluginów.
- [ ] Przeprowadzić testy awarii zapisu świata.
- [ ] Uzupełnić dokumentację konfiguracji i administracji.
- [ ] Przygotować procedurę backupu i bezpiecznego shutdown.
- [ ] Opublikować listę wspieranych i niewspieranych funkcji.

**Akceptacja:** znane ograniczenia są udokumentowane, testy regresyjne i obciążeniowe mają powtarzalne wyniki, a wydanie nie obiecuje niezaimplementowanych funkcji.

---

## Zasady aktualizacji roadmapy

- Zadania można dzielić na mniejsze checkboxy, jeśli praca tego wymaga.
- Nie usuwaj zadań tylko dlatego, że są trudne.
- Jeśli zmienia się architektura, dodaj krótkie ADR w `docs/decisions/`.
- Każde zadanie powinno mieć mierzalny rezultat.
- W razie blokady dodaj sekcję `## Blokery` z opisem problemu i wymaganych decyzji.

## Blokery

- [x] Potwierdzenie dokładnego numeru protokołu i źródeł danych dla Minecraft Java Edition 26.3: `docs/protocol/data-sources.md`.
- [x] Wybór ostatecznej nazwy projektu: ADR 0001.
- [x] Wybór licencji projektu: ADR 0003.


## Zasady GitHub dla każdego etapu

- [ ] Przed rozpoczęciem etapu sprawdzono `git status`, gałąź i remote.
- [ ] Zmiany są podzielone na małe, logiczne commity.
- [ ] Przed commitem sprawdzono diff i uruchomiono właściwe testy oraz `cargo fmt`.
- [ ] Commit ma czytelny komunikat (najlepiej Conventional Commits).
- [ ] Commit został wypchnięty na właściwą gałąź GitHub, jeśli remote i uprawnienia są dostępne.
- [ ] W raporcie etapu podano hash commita, wynik testów i status push.
