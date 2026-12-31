use crate::geo::Geo;
use serde::Serialize;
use std::net::IpAddr;

#[derive(Debug, Serialize)]
pub struct Trace {
    pub target: String,
    pub destination: IpAddr,
    pub interface: String,
    pub source: IpAddr,
    pub protocol: String,
    pub port: Option<u16>,
    pub dns: Option<IpAddr>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    #[serde(flatten)]
    pub trace: Trace,
    pub rounds: Vec<Vec<Sample>>,
    pub quality: crate::quality::Quality,
    pub verdict: crate::route::Verdict,
}

#[derive(Clone, Debug, Serialize)]
pub struct Sample {
    pub ttl: u8,
    pub ip: Option<IpAddr>,
    pub geo: Geo,
    pub rtt_ms: Option<f64>,
    pub status: String,
    pub target: bool,
}
