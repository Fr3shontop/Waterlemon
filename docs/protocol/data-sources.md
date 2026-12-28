# Źródła danych dla Minecraft: Java Edition 26.3

Stan na 2026-12-28. Obowiązuje zasada: jeśli czegoś nie ma w poniższych źródłach, nie zgadujemy.

## Potwierdzona wersja

Wartości pochodzą z pliku `version.json` w oficjalnym `server.jar`:

| Pole | Wartość |
| --- | --- |
| Wersja | 26.3, wydanie stabilne z 2026-09-15 |
| Numer protokołu | 777 |
| DataVersion (`world_version`) | 5023 |
| Wersja data packa | 121.0 |
| Wersja resource packa | 97.1 |
| Wymagana Java | 25 |

Te same wartości, poza wersją Javy, podaje mcmeta. Numer protokołu 777 potwierdza też minecraft.wiki.

## Źródło główne: Mojang

| Plik | SHA-1 |
| --- | --- |
| [Metadane 26.3](https://piston-meta.mojang.com/v1/packages/bf32ea63c2916b974ab4eaa7af9b7b5a333b6448/26.3.json) | `bf32ea63c2916b974ab4eaa7af9b7b5a333b6448` |
| [server.jar](https://piston-data.mojang.com/v1/objects/33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c/server.jar) | `33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c` |

Adres metadanych pochodzi z [manifestu wersji](https://piston-meta.mojang.com/mc/game/version_manifest_v2.json).

### Gdzie szukać danych

| Dane | Źródło |
| --- | --- |
| ID pakietów | `reports/packets.json` |
| Rejestry i ich ID | `reports/registries.json` |
| Bloki i stany bloków | `reports/blocks.json` |
| Lista typów data components | `reports/registries.json`, rejestr `minecraft:data_component_type` |
| Domyślne komponenty przedmiotów | `reports/minecraft/components/item/` |
| Parametry biomów | `reports/biome_parameters/` |
| Komendy | `reports/commands.json` |
| Układ pól pakietów i typy codeców | klasy `net.minecraft.network` w `server-26.3.jar` |
| Formaty świata i NBT | klasy gry w `server-26.3.jar`, objaśnienia na wiki |

Raporty **nie zawierają** układu pól pakietów. Plik `server-26.3.jar` znajduje się wewnątrz `server.jar`, a jego klasy nie są zaciemnione, więc nazwy i typy pól można odczytać narzędziem `javap` z JDK. Korzystamy z nich wyłącznie do ustalania faktów: kolejności pól, typów i limitów. Nie kopiujemy kodu.

### Odtworzenie raportów

Potrzebna jest Java 25 w `PATH`. Polecenia PowerShell uruchom w katalogu głównym repozytorium; katalog `mojang-data/` jest ignorowany przez Git.

```powershell
$dir = New-Item -ItemType Directory -Force mojang-data/26.3
$jar = Join-Path $dir server.jar
$ProgressPreference = 'SilentlyContinue'
Invoke-WebRequest -UseBasicParsing -OutFile $jar 'https://piston-data.mojang.com/v1/objects/33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c/server.jar'
if ((Get-FileHash $jar -Algorithm SHA1).Hash -ne '33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c') { throw 'Zła suma SHA-1 pliku server.jar' }
Push-Location $dir
java '-DbundlerMainClass=net.minecraft.data.Main' -jar server.jar --reports --output generated
Pop-Location
Get-FileHash (Join-Path $dir 'generated/reports/*.json') -Algorithm SHA256 | Format-Table -Wrap Hash, Path
```

Dwa niezależne uruchomienia dały identyczne pliki. Oczekiwane sumy:

| Raport | Rozmiar (B) | SHA-256 |
| --- | ---: | --- |
| `blocks.json` | 7330564 | `7a0de8aaf7b04d00c40b8ffdc4cfe75184cff2e821d336a020573201867105a4` |
| `commands.json` | 583592 | `776c67b0209b88fabc20cd609d9e9967e147194f1f6dc165daaf2972fa1eae6e` |
| `datapack.json` | 17505 | `21f23da5827efdcf318e6e9a3b88f842635875758b3f03e6f359a3b1f99d9247` |
| `json-rpc-api-schema.json` | 36577 | `b19efd5a84dc8709c3b067e63567350f6f129c2c1f7c0c335469d40c28cd1f6e` |
| `packets.json` | 19023 | `2f0486311f18b7d3ec232028f3bff82c657d2f0240d2d65a3df40408db926886` |
| `registries.json` | 536272 | `51f62d56f8bd0e9134ee88dd9226b64e9e56cf6a32377540d44291bf47ecdac6` |

### Liczba pakietów

| Stan | Do klienta | Do serwera |
| --- | ---: | ---: |
| `handshake` | 0 | 1 |
| `status` | 2 | 2 |
| `login` | 6 | 5 |
| `configuration` | 21 | 10 |
| `play` | 144 | 69 |

Razem 260 pakietów. Raport zawiera też 95 rejestrów, 1286 bloków, 35723 stany bloków, 1658 przedmiotów, 161 typów encji i 122 typy data components.

## Źródła pomocnicze

Linki prowadzą do konkretnych rewizji, bo wiki zmienia się wraz z nowymi wersjami gry.

| Temat | Rewizja |
| --- | --- |
| Pakiety | [3944637](https://minecraft.wiki/w/Java_Edition_protocol/Packets?oldid=3944637) |
| Typy danych protokołu | [3961035](https://minecraft.wiki/w/Java_Edition_protocol/Data_types?oldid=3961035) |
| Rejestry w protokole | [3953811](https://minecraft.wiki/w/Java_Edition_protocol/Registries?oldid=3953811) |
| Slot i komponenty przedmiotu | [3763756](https://minecraft.wiki/w/Java_Edition_protocol/Slot_data?oldid=3763756) |
| Szyfrowanie | [3932431](https://minecraft.wiki/w/Java_Edition_protocol/Encryption?oldid=3932431) |
| Chunk w protokole | [3939300](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format?oldid=3939300) |
| Data components | [3963055](https://minecraft.wiki/w/Data_component_format?oldid=3963055) |
| NBT | [3918287](https://minecraft.wiki/w/NBT_format?oldid=3918287) |
| Pliki regionów | [3928243](https://minecraft.wiki/w/Region_file_format?oldid=3928243) |
| Chunk na dysku | [3951224](https://minecraft.wiki/w/Chunk_format?oldid=3951224) |
| Struktura zapisu świata | [3935321](https://minecraft.wiki/w/Java_Edition_level_format?oldid=3935321) |

[mcmeta 26.3](https://github.com/misode/mcmeta/tree/26.3-summary) to przetworzone dane z oficjalnych plików, użyte do kontroli wersji.

### Wynik kontroli krzyżowej

Kolejność pakietów na wiki (rewizja 3944637) porównano z `packets.json`: zgadza się **260 z 260** ID, we wszystkich stanach i kierunkach.

Strona o pakietach jawnie dotyczy 26.3. Pozostałych stron nie porównano z klasami gry, a część edytowano już po wydaniu 26.4, więc mogą opisywać nowszą wersję. Przed implementacją każdego formatu trzeba sprawdzić go w klasach 26.3.

## Zasady prawne

- [EULA](https://www.minecraft.net/en-us/eula) zabrania rozpowszechniania plików Mojang bez zgody. Nie commitujemy plików JAR, zdekompilowanego kodu ani surowych raportów.
- Treść minecraft.wiki jest na licencji CC BY-NC-SA 3.0. Linkujemy do niej, nie kopiujemy tekstu ani tabel.
