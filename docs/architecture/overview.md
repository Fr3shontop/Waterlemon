# Architektura

Ten dokument opisuje architekturę docelową. **Na razie istnieją tylko `server`, `config` i `common`.** Każdy następny crate powstaje dopiero w etapie, który go potrzebuje, zgodnie z [TASK.md](../../TASK.md).

## Podział na crate'y

Crate `config` leży w `crates/config`, a jego pakiet nazywa się `waterlemon-config`. Pozostałe są nazwane tak samo.

| Crate | Odpowiedzialność |
| --- | --- |
| `server` | binarka `waterlemon`, uruchamianie i składanie modułów |
| `config` | wczytywanie i walidacja konfiguracji |
| `common` | wspólne typy: docelowa wersja gry, później UUID, pozycje i wektory |
| `protocol` | framing, codec, typy pakietów, stany protokołu |
| `networking` | połączenia, sesje, routing pakietów |
| `auth` | logowanie i weryfikacja sesji |
| `data` | rejestry i dane konkretnej wersji Minecrafta |
| `nbt` | parser i serializer NBT |
| `world` | chunki, regiony, generowanie i zapis świata |
| `gameplay` | gracze, encje, tick, mechaniki |
| `commands` | dispatcher komend i argumenty |
| `permissions` | uprawnienia i role |
| `events` | zdarzenia i event bus |
| `plugin-api` | publiczne typy dla pluginów |
| `plugin-runtime` | cykl życia pluginów, sandbox, funkcje hosta |

## Zasady zależności

- `server` jest warstwą kompozycji: może zależeć od wszystkich, od niego nie zależy nikt.
- `common` nie zależy od żadnego innego crate'a projektu.
- `protocol` nie zawiera logiki gry, a `world` nie zna warstwy TCP.
- `plugin-api` nie ujawnia prywatnych struktur serwera.
- Cykle między crate'ami są niedozwolone.

## Droga pakietu

```text
TCP → framing → deszyfrowanie i dekompresja → codec → sesja → kanał bounded → tick świata
```

Każda strzałka jest granicą, na której dane mogą zostać odrzucone. Błąd kończy połączenie danego klienta, a nie proces serwera. Odpowiedzi wracają tą samą drogą w odwrotnym kierunku.

Dokładną kolejność szyfrowania, kompresji i framingu trzeba potwierdzić w źródłach przed implementacją. Powyższy schemat pokazuje podział odpowiedzialności, a nie format bajtów.

### Stany protokołu

Oficjalny raport dla 26.3 wymienia pięć stanów: `handshake`, `status`, `login`, `configuration` i `play`. ID pakietu ma znaczenie tylko razem ze stanem i kierunkiem, więc typy w `protocol` muszą uwzględniać wszystkie trzy elementy.

## Współbieżność

| Praca | Gdzie działa |
| --- | --- |
| Sockety, sesje, timeouty | Tokio |
| Zmiany stanu świata | jeden właściciel: pętla ticka |
| Kosztowne obliczenia, np. generowanie chunków | osobna pula wątków, gdy pomiary wykażą potrzebę |
| Zapis świata | poza ścieżką ticka, z obsługą błędów |

Moduły komunikują się kanałami o ograniczonej pojemności. Dla każdego kanału trzeba określić, co dzieje się po zapełnieniu: oczekiwanie, odrzucenie danych albo rozłączenie klienta.

## Granice zaufania

- **Klient** jest niezaufany. Długości, zakresy, UTF-8, enumy i indeksy są sprawdzane przed alokacją i użyciem. Pozycję, ekwipunek i uprawnienia ustala serwer.
- **Plugin** jest niezaufany. Dostaje tylko przyznane funkcje hosta oraz limity pamięci i czasu.
- **Konfiguracja i pliki świata** mogą być uszkodzone. Błąd ma być czytelny i nie może prowadzić do cichego nadpisania danych.

## Dane wersji

Nazwę i numer protokołu docelowej wersji przechowuje `common`, bo potrzebuje ich wiele crate'ów. Rejestry i pozostałe dane specyficzne dla 26.3 trafiają do `data`, oddzielnie od logiki. Zasady ich pozyskiwania opisują [Źródła danych](../protocol/data-sources.md).
