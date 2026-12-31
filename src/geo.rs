use std::{
    fs::File,
    io::{BufRead, BufReader, Cursor, Read},
    net::IpAddr,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use flate2::read::MultiGzDecoder;
use maxminddb::{Reader, path};
use serde::{Deserialize, Serialize};

const BUNDLED_ASN: &[u8] = include_bytes!("../data/dbip-asn-lite-2026-12.mmdb.gz");
const BUNDLED_COUNTRY: &[u8] = include_bytes!("../data/dbip-country-lite-2026-12.mmdb.gz");
const MAX_MMDB_SIZE: u64 = 128 * 1024 * 1024;
pub(crate) const ASN_CN2: u32 = 4809;
pub(crate) const ASN_CT163: u32 = 4134;
pub(crate) const ASN_CUII: u32 = 9929;
pub(crate) const ASN_CMIN2: u32 = 58807;

#[derive(Clone, Debug, Serialize)]
pub struct Geo {
    pub asn: Option<u32>,
    pub organization: Option<String>,
    pub country: Option<String>,
    pub network: String,
}

impl Default for Geo {
    fn default() -> Self {
        Self {
            asn: None,
            organization: None,
            country: None,
            network: "unknown".to_owned(),
        }
    }
}

pub struct Database {
    asn: Reader<Vec<u8>>,
    country: Reader<Vec<u8>>,
}

#[derive(Default, Deserialize)]
struct AsnRecord {
    autonomous_system_number: Option<u32>,
    autonomous_system_organization: Option<String>,
}

impl Database {
    pub fn open(asn: Option<&Path>, country: Option<&Path>) -> Result<Self> {
        let asn = open_db(asn, BUNDLED_ASN, &["ASN"]).context("open ASN database")?;
        let country = open_db(country, BUNDLED_COUNTRY, &["Country", "City"])
            .context("open country database")?;
        Ok(Self { asn, country })
    }

    pub fn lookup(&self, ip: IpAddr) -> Geo {
        let ip = ip.to_canonical();
        if is_local(ip) {
            return Geo {
                network: "local".to_owned(),
                ..Geo::default()
            };
        }

        let record = self
            .asn
            .lookup(ip)
            .ok()
            .and_then(|result| result.decode::<AsnRecord>().ok().flatten())
            .unwrap_or_default();
        let asn = record
            .autonomous_system_number
            .filter(|number| *number != 0);
        let organization = record
            .autonomous_system_organization
            .filter(|name| !name.is_empty());
        let country = self
            .country
            .lookup(ip)
            .ok()
            .and_then(|result| {
                result
                    .decode_path::<&str>(&path!["country", "iso_code"])
                    .ok()
                    .flatten()
            })
            .filter(|code| is_country_code(code))
            .map(str::to_owned);

        Geo {
            asn,
            organization,
            country,
            network: asn.map_or("unknown", network_id).to_owned(),
        }
    }
}

fn open_db(
    path: Option<&Path>,
    bundled: &[u8],
    expected_types: &[&str],
) -> Result<Reader<Vec<u8>>> {
    let database = match path {
        Some(path) => File::open(path)
            .map(BufReader::new)
            .map_err(anyhow::Error::from)
            .and_then(read_db)
            .with_context(|| format!("read {}", path.display()))?,
        None => read_db(Cursor::new(bundled)).context("read bundled database")?,
    };
    let kind = &database.metadata().database_type;
    ensure!(
        expected_types
            .iter()
            .any(|expected| kind.contains(expected)),
        "expected {} database, got {kind}",
        expected_types.join(" or ")
    );
    Ok(database)
}

fn read_db(mut source: impl BufRead) -> Result<Reader<Vec<u8>>> {
    let mut bytes = Vec::new();
    if source.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        MultiGzDecoder::new(source)
            .take(MAX_MMDB_SIZE + 1)
            .read_to_end(&mut bytes)?;
    } else {
        source.take(MAX_MMDB_SIZE + 1).read_to_end(&mut bytes)?;
    }
    ensure!(bytes.len() as u64 <= MAX_MMDB_SIZE, "MMDB exceeds 128 MiB");
    Reader::from_source(bytes).context("invalid MMDB")
}

fn is_local(ip: IpAddr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    match ip {
        IpAddr::V4(ip) => {
            let [first, second, ..] = ip.octets();
            ip.is_private() || ip.is_link_local() || (first == 100 && (64..128).contains(&second))
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

pub(crate) fn is_country_code(code: &str) -> bool {
    code.len() == 2
        && code.bytes().all(|byte| byte.is_ascii_uppercase())
        && !matches!(code, "AP" | "EU" | "UN" | "XX" | "ZZ")
}

pub(crate) fn network_id(asn: u32) -> &'static str {
    match asn {
        ASN_CN2 => "cn2",
        ASN_CT163 => "ct163",
        23764 => "ctg",
        4837 => "cu169",
        ASN_CUII => "cuii",
        10099 => "cug",
        9808 => "cmnet",
        58453 => "cmi",
        ASN_CMIN2 => "cmin2",
        4538 => "cernet",
        7497 => "cstnet",
        0 => "unknown",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use super::*;

    fn bundled() -> &'static Database {
        static DB: OnceLock<Database> = OnceLock::new();
        DB.get_or_init(|| Database::open(None, None).unwrap())
    }

    #[test]
    fn bundled_data_contains_asn_and_country_for_ipv4() {
        let geo = bundled().lookup("8.8.8.8".parse().unwrap());
        assert_eq!(geo.asn, Some(15169));
        assert_eq!(geo.country.as_deref(), Some("US"));
        assert!(geo.organization.as_deref().unwrap().contains("Google"));
        assert_eq!(geo.network, "other");
    }

    #[test]
    fn bundled_data_contains_asn_for_ipv6_and_its_ipv4_mapping() {
        let cloudflare = bundled().lookup("2606:4700:4700::1111".parse().unwrap());
        assert_eq!(cloudflare.asn, Some(13335));

        let mapped = bundled().lookup("::ffff:8.8.8.8".parse().unwrap());
        assert_eq!(mapped.asn, Some(15169));
        assert_eq!(mapped.country.as_deref(), Some("US"));
    }

    #[test]
    fn local_addrs_do_not_get_asn_or_country() {
        for ip in [
            "192.168.1.5",
            "100.64.0.1",
            "169.254.2.1",
            "::1",
            "fd00::1",
            "fe80::1",
        ] {
            let geo = bundled().lookup(ip.parse().unwrap());
            assert_eq!(geo.network, "local", "{ip}");
            assert_eq!(geo.asn, None, "{ip}");
            assert_eq!(geo.country, None, "{ip}");
        }
    }

    #[test]
    fn an_explicit_database_error_is_reported() {
        assert!(Database::open(Some(Path::new("data/no-such-db.mmdb")), None).is_err());
        assert!(Database::open(None, Some(Path::new("README.md"))).is_err());
    }

    #[test]
    fn database_roles_are_checked() {
        let path = Path::new("data/dbip-country-lite-2026-12.mmdb.gz");
        assert!(Database::open(Some(path), None).is_err());
    }

    #[test]
    fn raw_and_gzipped_records_are_equivalent() {
        let mut bytes = Vec::new();
        MultiGzDecoder::new(BUNDLED_ASN)
            .read_to_end(&mut bytes)
            .unwrap();
        let raw = read_db(Cursor::new(bytes)).unwrap();
        let zipped = read_db(Cursor::new(BUNDLED_ASN)).unwrap();
        for ip in ["8.8.8.8", "2606:4700:4700::1111", "2001:db8::1"] {
            let ip = ip.parse().unwrap();
            let number = &path!["autonomous_system_number"];
            let raw_asn = raw.lookup(ip).unwrap().decode_path::<u32>(number).unwrap();
            let zipped_asn = zipped
                .lookup(ip)
                .unwrap()
                .decode_path::<u32>(number)
                .unwrap();
            assert_eq!(raw_asn, zipped_asn, "{ip}");
        }
    }

    #[test]
    fn missing_metadata_stays_unknown() {
        let geo = bundled().lookup("2001:db8::1".parse().unwrap());
        assert_eq!(geo.network, "unknown");
        assert_eq!(geo.asn, None);
    }
}
