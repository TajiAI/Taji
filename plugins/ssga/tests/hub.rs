//! SSGA's holdings on the hub: over a local vendor serving a workbook, a
//! `constituents` read of `index:$SPX` walks to `ssga` and answers its
//! members, largest weight first; `index:$NDX` is `not_served` naming why.

use std::io::Write as _;
use std::sync::Arc;

use arrow::array::{Array, AsArray};
use taji_plugin::vendor::brokerage::{DataProduct, Get, Policy, ProviderId, ReadError};
use taji_trading::hub::Hub;
use taji_trading::hub::fake::{self, store as a_store};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FILE: &str = "/library-content/products/fund-data/etfs/us/holdings-daily-us-en-spy.xlsx";

/// A one-sheet workbook of `rows`, each cell an inline string or a number.
fn workbook(rows: &[&[&str]]) -> Vec<u8> {
    let cell = |c: &str| match c.parse::<f64>() {
        Ok(_) => format!("<c><v>{c}</v></c>"),
        Err(_) => format!("<c t=\"inlineStr\"><is><t>{c}</t></is></c>"),
    };
    let data: String = (rows.iter())
        .map(|row| {
            format!(
                "<row>{}</row>",
                row.iter().map(|c| cell(c)).collect::<String>()
            )
        })
        .collect();
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let pkg = "http://schemas.openxmlformats.org/package/2006/relationships";
    let parts = [
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
             <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
             </Types>"
                .to_string(),
        ),
        (
            "_rels/.rels",
            format!(
                "<Relationships xmlns=\"{pkg}\"><Relationship Id=\"rId1\" \
                 Type=\"{rel}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                "<workbook xmlns=\"{main}\" xmlns:r=\"{rel}\"><sheets>\
                 <sheet name=\"holdings\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                "<Relationships xmlns=\"{pkg}\"><Relationship Id=\"rId1\" \
                 Type=\"{rel}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!("<worksheet xmlns=\"{main}\"><sheetData>{data}</sheetData></worksheet>"),
        ),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in parts {
        zip.start_file(name, stored).expect("a part");
        zip.write_all(body.as_bytes()).expect("written");
    }
    zip.finish().expect("a workbook").into_inner()
}

/// SSGA's file as it lays it out: fund lines, the header, members, the cash
/// row, a note.
fn spy() -> Vec<u8> {
    workbook(&[
        &["Fund Name:", "State Street SPDR S&amp;P 500 ETF Trust"],
        &["Holdings:", "As of 01-Dec-2026"],
        &["Name", "Ticker", "Identifier", "SEDOL", "Weight"],
        &[
            "BERKSHIRE HATHAWAY INC CL B",
            "BRK.B",
            "000000DD4",
            "0000002",
            "1.5",
        ],
        &["APPLE INC", "AAPL", "000000AA0", "0000001", "8.25"],
        &["US DOLLAR", "-", "-", "-", "0.125"],
        &["Portfolio holdings are as of the date indicated."],
    ])
}

/// The hub over a fresh store with ssga alone, on `server`, linked.
fn hub(server: &MockServer) -> (tempfile::TempDir, Arc<Hub>) {
    let (tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        vec![Arc::new(ssga::source::Ssga::at(server.uri()))],
        tokio::runtime::Handle::current(),
        store,
    );
    fake::reseat(&hub, ssga::provider());
    (tmp, hub)
}

/// `symbol`'s `constituents` through the hub's walk: the one part's
/// provider, its symbols in order, and how many rows have no `last`.
async fn get(
    hub: &Hub,
    symbol: &str,
) -> Result<(Option<ProviderId>, Vec<String>, usize), ReadError> {
    let now = taji_plugin::clock::now().as_second();
    let g = Get::new(
        DataProduct::Constituents,
        vec![symbol.parse().expect("an index")],
        now,
    );
    let answer = (hub.get(&g, &Policy::default(), now).await?).expect("rows, not a miss");
    let [part] = answer.parts.as_slice() else {
        panic!("one part: {answer:?}");
    };
    let batch = part.rows.batch().expect("rows");
    let symbols = (batch.column_by_name("symbol").expect("symbol"))
        .as_string::<i32>()
        .iter()
        .map(|s| s.expect("a symbol").to_string())
        .collect();
    let unquoted = batch.column_by_name("last").expect("last").null_count();
    Ok((part.provider, symbols, unquoted))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hub_answers_spxs_members_from_ssga() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(FILE))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(spy()))
        .mount(&server)
        .await;
    let (_tmp, hub) = hub(&server);

    let (provider, symbols, unquoted) = get(&hub, "index:$SPX").await.expect("answered");
    assert_eq!(provider, Some(ssga::provider()));
    assert_eq!(symbols, ["AAPL", "BRK.B"]);
    assert_eq!(unquoted, 2, "no quoter: the day figures null");

    match get(&hub, "index:$NDX").await {
        Err(ReadError::NotServed { skipped, .. }) => assert!(
            (skipped.iter()).any(|s| s.provider == ssga::provider() && s.reason.contains("$NDX")),
            "{skipped:?}"
        ),
        other => panic!("not served: {other:?}"),
    }
}

/// What `FACTS` declares is what the workbook's decoded rows fill.
#[test]
fn the_decoded_rows_fill_what_facts_declares() {
    use taji_plugin::vendor::brokerage::InstrumentClass;
    use taji_plugin::vendor::brokerage::read::Filled;
    use taji_plugin::vendor::{Rows, Unit};

    let ask = Unit {
        product: DataProduct::Constituents,
        class: InstrumentClass::Index,
        asked: Some("index:$SPX".parse().unwrap()),
        from: None,
        to: None,
        limit: None,
        words: Default::default(),
        refresh: false,
    };
    let facts = &ssga::source::FACTS;
    let page = bytes::Bytes::from(spy());
    let raw = (facts.parse)(ssga::FORMAT, &[page], &ask, 0).expect("parsed");
    let Rows::Constituents(rows) = (facts.rows)(DataProduct::Constituents, &raw, 0) else {
        panic!("constituents rows")
    };
    taji_plugin::vendor::assert_fills(
        facts,
        InstrumentClass::Index,
        DataProduct::Constituents,
        rows.iter().flat_map(Filled::filled),
    );
}
