# Bundled IP databases

IP Geolocation by [DB-IP](https://db-ip.com). These unmodified December 2026
databases are distributed under the
[Creative Commons Attribution 4.0 International license](https://creativecommons.org/licenses/by/4.0/).

| File | Upstream source | SHA-256 of the gzip file |
| --- | --- | --- |
| `dbip-asn-lite-2026-12.mmdb.gz` | [ASN Lite](https://db-ip.com/db/download/ip-to-asn-lite) · [Archive](https://download.db-ip.com/free/dbip-asn-lite-2026-12.mmdb.gz) | `40a9148609ed5ac359333ef25ded3c15d96ec81f5a54379e2b656c35f56fb83f` |
| `dbip-country-lite-2026-12.mmdb.gz` | [Country Lite](https://db-ip.com/db/download/ip-to-country-lite) · [Archive](https://download.db-ip.com/free/dbip-country-lite-2026-12.mmdb.gz) | `377db6bea7629904eace4bfc84291d1bf9008bc05c71a1b24af2ffa37b10c521` |

The upstream download pages publish checksums for the uncompressed files.
To update the bundled snapshot, download both MMDB gzip archives for the same
month and compare each decompressed file against its published checksum. Update
the filenames, release month and checksums here and the bundled paths in
`src/geo.rs`. Run the tests before releasing the new snapshot.

Lookups run locally. The databases describe the responding IP address and can
have missing, outdated or approximate records.
