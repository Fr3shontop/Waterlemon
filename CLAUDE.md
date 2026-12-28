# CLAUDE.md — Rust Minecraft Server Engine

## 1. Cel projektu

Tworzymy od podstaw, w języku Rust, niezależny silnik serwera **Minecraft: Java Edition 26.3**. Projekt może inspirować się architekturą i zakresem funkcji [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), ale nie jest jego forkiem ani kopią kodu.

Docelowo serwer ma:
- obsługiwać klientów Minecraft Java Edition w zadeklarowanej wersji 26.3;
- implementować możliwie wiernie mechaniki vanilla;
- być wydajny, stabilny, bezpieczny i modularny;
- udostępniać publiczne API oraz SDK do tworzenia pluginów;
- wspierać pluginy sandboxowane przez WebAssembly;
- posiadać czytelną dokumentację dla administratorów i developerów pluginów.

**Nie deklaruj kompatybilności, której nie potwierdzają testy.** Na początku wspierana jest wyłącznie Java Edition. Bedrock, Bukkit, Spigot, Paper, Fabric i Forge są poza zakresem pierwszych etapów.

## 2. Zasady pracy agenta

1. Zanim zmienisz kod, sprawdź aktualną strukturę repozytorium, `TASK.md`, `Cargo.toml`, istniejące testy i dokumentację.
2. Nie zakładaj, że repozytorium jest puste. Zachowuj istniejące działające rozwiązania.
3. Realizuj zadania z `TASK.md` małymi, logicznymi krokami. Nie próbuj implementować całego Minecrafta w jednym przebiegu.
4. Przed rozpoczęciem zadania ustal jego kryteria akceptacji. Po wykonaniu uruchom odpowiednie formatowanie, lint i testy.
5. Oznaczaj zadanie jako ukończone w `TASK.md` dopiero wtedy, gdy kryteria akceptacji są spełnione i testy przechodzą.
6. Jeśli brakuje informacji o protokole 26.3, nie zgaduj identyfikatorów pakietów, pól, rejestrów ani formatów. Zdobądź wiarygodne dane wersji i zapisz źródło w dokumentacji.
7. Jeśli wymaganie jest niejasne lub sprzeczne z protokołem, opisz problem i zaproponuj bezpieczne rozwiązanie zamiast wymyślać zachowanie.
8. Nie usuwaj testów ani nie osłabiaj ich asercji tylko po to, aby build przeszedł.
9. Nie zostawiaj atrap, `todo!()`, `unimplemented!()` ani pozornie działających implementacji w ścieżkach oznaczonych jako ukończone. Niedokończone funkcje muszą być jawnie oznaczone i nie mogą powodować fałszywej deklaracji kompatybilności.
10. Po każdej większej zmianie podsumuj: co zmieniono, jakie testy uruchomiono, wynik oraz znane ograniczenia.

## 3. Zasady techniczne

- Używaj stabilnego Rust (stable), chyba że konkretna zależność wymaga inaczej.
- Używaj Cargo Workspace i dziel kod na crate'y według odpowiedzialności.
- Preferuj bezpieczny Rust. `unsafe` jest dopuszczalne tylko wtedy, gdy jest konieczne, ograniczone do małego modułu, udokumentowane i przetestowane.
- Nie blokuj wątków Tokio operacjami CPU-heavy ani synchronicznym I/O.
- Nie używaj `unwrap()`/`expect()` w kodzie obsługującym dane sieciowe lub dane użytkownika. Błędy zwracaj jawnie przez `Result` i własne typy błędów.
- Waliduj wszystkie dane od klienta: długości, zakresy, UTF-8, enumy, indeksy, rozmiary buforów i limity zasobów.
- Unikaj nieograniczonych kolejek, alokacji i zadań. Ustalaj limity oraz backpressure.
- Nie twórz globalnego mutowalnego stanu bez uzasadnienia.
- API publiczne powinno być minimalne, typowane, udokumentowane i możliwie stabilne.
- Używaj `cargo fmt`, `cargo clippy --workspace --all-targets --all-features` (jeśli feature'y są dostępne) i `cargo test --workspace`.
- Dodawaj testy jednostkowe, integracyjne, regresyjne i fuzzing tam, gdzie ma to sens.

## 4. Proponowany stack

Wybór zależności powinien być potwierdzony podczas implementacji i zapisany w `Cargo.toml`. Nie dodawaj crate'ów bez potrzeby.

- Async runtime i TCP: `tokio`
- Serializacja konfiguracji: `serde`, `toml`
- Logowanie/diagnostyka: `tracing`, `tracing-subscriber`
- Błędy: `thiserror` (biblioteki), `anyhow` (warstwa aplikacji, jeśli uzasadnione)
- Plugin WASM: `wasmtime`
- Interfejs komponentów WASM: WIT / `wit-bindgen` zgodnie z dobraną wersją Wasmtime
- Testy własnościowe: `proptest`
- Fuzzing: `cargo-fuzz` w osobnym etapie

Nie przywiązuj projektu do konkretnej wersji zależności bez sprawdzenia kompatybilności i MSRV.

## 5. Architektura docelowa

Przykładowy układ Cargo Workspace (może ewoluować, ale granice odpowiedzialności muszą pozostać jasne):

```text
/
├── Cargo.toml
├── Cargo.lock
├── CLAUDE.md
├── TASK.md
├── README.md
├── crates/
│   ├── server/          # binarka, uruchamianie i składanie modułów
│   ├── config/          # konfiguracja i walidacja
│   ├── common/          # wspólne typy, UUID, pozycje, wektory
│   ├── protocol/        # framing, codec, packet types, stany protokołu
│   ├── networking/      # połączenia, sesje i routing pakietów
│   ├── auth/            # logowanie i weryfikacja sesji
│   ├── data/            # rejestry i dane konkretnej wersji Minecrafta
│   ├── nbt/             # parser i serializer NBT
│   ├── world/           # chunki, regiony, generowanie i zapis świata
│   ├── gameplay/        # gracze, encje, tick, mechaniki
│   ├── commands/        # dispatcher komend i argumenty
│   ├── permissions/     # uprawnienia i role
│   ├── plugin-api/      # publiczne typy/API dla pluginów
│   ├── plugin-runtime/  # lifecycle, sandbox i host functions
│   └── events/          # zdarzenia i event bus
├── plugins/
│   └── examples/
├── docs/
│   ├── architecture/
│   ├── protocol/
│   ├── plugin-development/
│   └── decisions/
└── tests/
```

Nie twórz wszystkich crate'ów jako pustych szkieletów na samym początku. Dodawaj je wtedy, gdy pojawia się rzeczywista odpowiedzialność.

### Zasady zależności

- `common` nie może zależeć od `server`.
- `protocol` nie może zawierać logiki gameplay.
- `world` nie powinien zależeć od warstwy TCP.
- `plugin-api` nie może wymagać dostępu do prywatnych struktur serwera.
- `server` jest warstwą kompozycji i może łączyć pozostałe moduły.
- Unikaj cyklicznych zależności między crate'ami.
- Granice modułów egzekwuj przez typy i interfejsy, nie tylko przez strukturę folderów.

## 6. Model współbieżności

Docelowy podział odpowiedzialności:

- Tokio: sockety, sesje, timeouty, kanały, asynchroniczne I/O.
- Wątek/taska świata: kontrolowany tick i deterministyczne zmiany stanu świata.
- Rayon lub dedykowany pool: kosztowne obliczenia CPU, np. generowanie chunków i oświetlenie — dopiero gdy będzie potrzebne i zmierzone.
- Kanały bounded: komunikacja między siecią, tickiem, światem i workerami.
- Zapis świata: poza krytyczną ścieżką ticka, z kontrolą spójności i obsługą błędów.

Nie zakładaj, że `Arc<Mutex<...>>` wszędzie jest dobrym rozwiązaniem. Dobieraj model własności i synchronizacji do konkretnego przepływu danych. Nie pozwól, aby pojedynczy wolny plugin blokował tick lub całą sieć.

## 7. Protokół Minecraft 26.3

- Wspierana wersja docelowa: **Minecraft: Java Edition 26.3**.
- Przed implementacją packet ID i formatów ustal dokładny numer protokołu oraz źródła danych właściwe dla tej wersji.
- Traktuj protokół jako maszynę stanów. Rozdziel co najmniej Handshake, Status, Login, Configuration i Play — zgodnie z rzeczywistą specyfikacją 26.3.
- Oddziel framing TCP, kompresję, szyfrowanie, codec typów i definicje pakietów.
- Packet ID zależą od stanu i kierunku; nie używaj jednego globalnego mapowania bez potwierdzenia.
- Obsługuj VarInt/VarLong, UUID, stringi z limitami, NBT i pozostałe typy zgodnie ze specyfikacją.
- Parsowanie pakietów musi być odporne na ucięte, niepoprawne i złośliwe dane.
- Dodaj testy round-trip codeców i testy zgodności z rzeczywistymi klientami.
- Dane wygenerowane z oficjalnych lub legalnie dostępnych źródeł trzymaj oddzielnie od logiki. Zapisuj wersję źródła i sposób generowania.
- Nie kopiuj kodu Pumpkin ani innych projektów bez sprawdzenia licencji i obowiązków wynikających z niej.

## 8. Plugin system — wymagania

Pluginy są ważnym elementem projektu, ale ich runtime należy wdrażać po ustabilizowaniu podstawowego API serwera.

### Pierwszy docelowy runtime: WebAssembly

Preferuj WASM jako podstawowy format pluginów:
- sandbox i jawne uprawnienia;
- kontrolowany dostęp do API hosta;
- limity pamięci, czasu wykonania i liczby zasobów;
- wersjonowanie interfejsu;
- kontrolowany lifecycle: discover, load, enable, disable, unload;
- izolacja błędów pluginu;
- logowanie, diagnostyka i raportowanie błędów;
- możliwość odrzucenia pluginu o niezgodnej wersji API.

Zdefiniuj publiczne API przez WIT lub równoważny, wersjonowany kontrakt. Nie wystawiaj bezpośrednio wewnętrznych struktur serwera.

### API pluginów

Docelowo plugin może:
- rejestrować komendy;
- subskrybować zdarzenia;
- anulować zdarzenia, dla których anulowanie jest dozwolone;
- odczytywać i modyfikować dane gracza w granicach API;
- wysyłać wiadomości;
- zarządzać uprawnieniami i konfiguracją;
- rejestrować zadania/timery;
- korzystać z ograniczonego API świata.

Każda funkcja API musi mieć opis uprawnień, wątkowości, kosztu, błędów i stabilności.

### Native plugins

Dynamiczne biblioteki natywne nie są domyślnym mechanizmem pluginów. Można je rozważyć później jako świadomie włączaną opcję dla zaufanych administratorów. Wymagają stabilnego ABI, izolacji ryzyka i jasnego ostrzeżenia, że kod natywny może wykonać dowolne operacje procesu.

### Kompatybilność

Nie deklaruj obsługi Bukkit/Paper/Spigot. Własne API pluginów oznacza własny ekosystem, chyba że osobna warstwa kompatybilności zostanie zaprojektowana i przetestowana.

## 9. Jakość, bezpieczeństwo i wydajność

- Każdy parser sieciowy musi mieć limity rozmiaru i testy błędnych danych.
- Nigdy nie ufaj klientowi w kwestii pozycji, ekwipunku, uprawnień ani wyników akcji.
- Używaj timeoutów, limitów połączeń, limitów pakietów i ochrony przed resource exhaustion.
- Sekrety i tokeny nie mogą trafiać do logów.
- Tryb offline musi być jawnie konfigurowany i opisany jako nieodpowiedni dla publicznych serwerów bez dodatkowych zabezpieczeń.
- Nie zapisuj świata w sposób, który może utracić dane przy błędzie lub zamknięciu procesu.
- Wydajność mierz benchmarkami; nie optymalizuj na podstawie intuicji.
- Dodaj metryki tick time, liczby graczy, ruchu sieciowego, czasu generowania chunków i opóźnień zadań.
- Używaj testów regresyjnych dla wykrytych błędów.

## 10. Standard zakończenia zadania

Zadanie można oznaczyć jako ukończone tylko wtedy, gdy:
1. implementacja realizuje opisane zachowanie;
2. testy obejmują przypadki poprawne i błędne;
3. `cargo fmt --all -- --check` przechodzi;
4. odpowiednie `cargo test` przechodzi;
5. Clippy nie zgłasza nowych, niewyjaśnionych problemów;
6. dokumentacja została zaktualizowana;
7. ograniczenia i brakujące elementy są jawnie opisane.

W podsumowaniu pracy podaj:
- wykonane zmiany;
- najważniejsze pliki/crate'y;
- komendy testowe i ich wyniki;
- pozostałe problemy;
- następne zadanie z `TASK.md`.

## 11. Priorytet

Najważniejsze jest zbudowanie małego, działającego i testowalnego serwera krok po kroku. Najpierw poprawne połączenie i Status/Ping, potem Login, następnie minimalny świat i dopiero później rozbudowane mechaniki oraz pluginy. Nie poświęcaj poprawności protokołu, bezpieczeństwa ani jakości architektury dla pozornego szybkiego postępu.


## Git, GitHub i obowiązkowe commitowanie

Git jest integralną częścią pracy. Nie odkładaj commitowania na koniec projektu.

### Zasady pracy z repozytorium
- Na początku sprawdź `git status`, aktualną gałąź, ostatnie commity oraz konfigurację remote (`git remote -v`).
- Pracuj na istniejącym repozytorium i respektuj jego aktualne zasady. Nie nadpisuj cudzych, niezacommitowanych zmian.
- Jeśli repozytorium nie ma remote GitHub, nie wymyślaj adresu. Poproś użytkownika o URL repozytorium lub uprawnienia/informacje niezbędne do jego skonfigurowania.
- Nie wykonuj `git reset --hard`, `git clean -fd`, force push ani innych destrukcyjnych operacji bez wyraźnej zgody użytkownika.
- Nie commituj sekretów, tokenów, haseł, plików `.env`, prywatnych kluczy, danych użytkowników ani lokalnych artefaktów builda. Sprawdź `.gitignore`.
- Nie zmieniaj historii opublikowanych commitów. Nie używaj `--force` / `--force-with-lease`, chyba że użytkownik wyraźnie o to poprosi i potwierdzi ryzyko.

### Kiedy i jak commitować
- Po każdym logicznie zamkniętym, przetestowanym fragmencie pracy utwórz commit.
- Nie rób jednego ogromnego commita obejmującego wiele niezależnych etapów.
- Przed commitem uruchom odpowiednie testy, formatowanie i kontrole jakości, co najmniej `cargo fmt --all -- --check` oraz właściwe testy crate'ów; dla zmian obejmujących cały workspace użyj `cargo test --workspace`, jeśli projekt jest już na to gotowy.
- Sprawdź `git diff` i `git diff --staged`; dodawaj do commita tylko pliki związane z danym zadaniem.
- Używaj krótkich, konkretnych komunikatów commitów, najlepiej w stylu Conventional Commits, np.:
  - `chore: initialize Rust workspace`
  - `feat(protocol): implement status ping`
  - `test(world): add chunk serialization tests`
  - `docs: document plugin API lifecycle`
  - `fix(networking): handle malformed handshake`
- Po commicie sprawdź `git status` i podaj użytkownikowi hash oraz krótkie podsumowanie commita.

### Push na GitHub
- Po każdym logicznym etapie, który jest gotowy do publikacji, wypchnij commit na skonfigurowaną gałąź GitHub, jeśli remote i uprawnienia są dostępne.
- Przed `git push` sprawdź nazwę gałęzi i upstream. Nie wypychaj na `main`/`master`, jeśli repozytorium ma inną ustaloną strategię pracy.
- Jeśli wymagany jest Pull Request, utwórz go tylko wtedy, gdy dostępne są odpowiednie narzędzia i uprawnienia; w przeciwnym razie podaj komendę/instrukcję dla użytkownika.
- Jeśli push się nie powiedzie (brak remote, brak autoryzacji, konflikt lub ochrona gałęzi), nie udawaj, że zmiany zostały opublikowane. Zostaw lokalny commit, opisz przyczynę i podaj następny krok.
- Nigdy nie umieszczaj tokenów ani danych uwierzytelniających w URL remote, logach, commitach ani odpowiedzi.

### Raport po wykonaniu zadania
Na końcu każdej sesji podaj:
1. Co zostało zmienione.
2. Jakie testy i kontrole uruchomiono oraz ich wynik.
3. Hash i komunikat commita (jeśli utworzono).
4. Czy push na GitHub się udał; jeśli tak, podaj gałąź, a jeśli nie — konkretny powód.
5. Co jest następnym zadaniem z `TASK.md`.

Jeżeli użytkownik wyraźnie poprosi o pracę bez commitowania lub bez pushowania, zastosuj się do tej prośby w danym zadaniu.
