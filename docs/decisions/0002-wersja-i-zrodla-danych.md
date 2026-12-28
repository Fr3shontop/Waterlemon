# 0002: Wersja docelowa i źródła danych

- Status: przyjęta
- Data: 2026-12-28

## Kontekst

Pakiety, rejestry i formaty danych zmieniają się między wersjami gry, więc serwer musi celować w jedną, dokładnie określoną wersję. W dniu decyzji najnowszym wydaniem było 26.4.1, ale projekt zakłada 26.3.

## Decyzja

1. Celem jest wydanie **26.3**: protokół **777**, DataVersion **5023**.
2. Źródłem prawdy jest oficjalny `server.jar` 26.3 o sprawdzonej sumie SHA-1 i raporty jego generatora danych.
3. minecraft.wiki i mcmeta służą do objaśnień i kontroli krzyżowej. Przy rozbieżności wygrywa źródło oficjalne.
4. Do repozytorium nie trafiają pliki Mojang, zdekompilowany kod ani surowe raporty. EULA zabrania rozpowszechniania plików Mojang bez zgody.

## Konsekwencje

- Klient w innej wersji, także 26.4.1, nie jest celem projektu.
- Każdy może odtworzyć dane lokalnie według [procedury](../protocol/data-sources.md). Generator wymaga Javy 25.
- Sposób dostarczania danych rejestrów do kodu Rust pozostaje otwarty. Trzeba go ustalić w osobnym ADR, zanim powstanie crate `data`.
- Zmiana wersji docelowej wymaga nowego ADR i ponownego sprawdzenia źródeł.
