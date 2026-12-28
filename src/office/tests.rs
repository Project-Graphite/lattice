use super::package::tests::packed;
use super::*;

const MAIN: &str =
    r#"<R><Relationship Id="r1" Type="x/officeDocument" Target="main/main.xml"/></R>"#;
const NAMES: &str = r#"xmlns:r="http://x/relationships""#;

fn opened(ending: &str, parts: &[(&str, &str)]) -> Office {
    let mut all = vec![("_rels/.rels", MAIN)];
    all.extend(parts);
    Office::read(packed(&all), ending).unwrap()
}

fn answered(office: &Office, path: &str) -> String {
    String::from_utf8(office.answer(path, "").unwrap().body).unwrap()
}

#[test]
fn a_word_file_is_shown_in_pages_with_its_changes_and_links() {
    let office = opened(
        "docx",
        &[
            (
                "main/main.xml",
                &format!(
                    r#"<document {NAMES}><body>
                    <p><r><t>Frost &lt;script&gt;</t></r><hyperlink r:id="r1"><r><t>good</t></r></hyperlink>
                       <hyperlink r:id="r2"><r><t>bad</t></r></hyperlink></p>
                    <p><ins author="Amy"><r><t>added</t></r></ins><del author="Amy"><r><delText>gone</delText></r></del></p>
                    <p><r><br type="page"/></r></p>
                    <tbl><tr><tc><p><r><t>Plum</t></r></p></tc></tr></tbl>
                    </body></document>"#
                ),
            ),
            (
                "main/_rels/main.xml.rels",
                r#"<R><Relationship Id="r1" Type="x/hyperlink" Target="https://a.test/?a=1&amp;b=2" TargetMode="External"/>
                   <Relationship Id="r2" Type="x/hyperlink" Target="javascript:alert(1)" TargetMode="External"/></R>"#,
            ),
        ],
    );
    let page = answered(&office, "/");
    assert_eq!(office.kind, Kind::Word);
    assert!(office.changes);
    assert_eq!(page.matches(r#"<section class="page""#).count(), 2);
    for wanted in [
        "Frost &lt;script&gt;",
        r#"<a href="https://a.test/?a=1&amp;b=2">"#,
        "<ins",
        "<del",
        "<table",
        "bad",
        "default-src 'none'",
    ] {
        assert!(page.contains(wanted), "{wanted}");
    }
    assert!(!page.contains("javascript:"));
}

#[test]
fn slides_take_their_place_from_their_layout_and_keep_their_notes() {
    let tree =
        |shapes: &str| format!(r#"<sld {NAMES}><cSld><spTree>{shapes}</spTree></cSld></sld>"#);
    let title = |place: &str, text: &str| {
        format!(
            r#"<sp><nvSpPr><cNvPr id="2" name="Title"/><nvPr><ph type="title"/></nvPr></nvSpPr><spPr>{place}</spPr>
               <txBody><bodyPr/><p><r><t>{text}</t></r></p></txBody></sp>"#
        )
    };
    let office = opened(
        "pptx",
        &[
            (
                "main/main.xml",
                &format!(
                    r#"<presentation {NAMES}><sldIdLst><sldId id="256" r:id="r1"/><sldId id="257" r:id="r2"/></sldIdLst><sldSz cx="9525000" cy="4762500"/></presentation>"#
                ),
            ),
            (
                "main/_rels/main.xml.rels",
                r#"<R><Relationship Id="r1" Type="x/slide" Target="one.xml"/><Relationship Id="r2" Type="x/slide" Target="lost.xml"/></R>"#,
            ),
            ("main/one.xml", &tree(&title("", "Late frost"))),
            (
                "main/_rels/one.xml.rels",
                r#"<R><Relationship Id="r1" Type="x/slideLayout" Target="layout.xml"/><Relationship Id="r2" Type="x/notesSlide" Target="notes.xml"/></R>"#,
            ),
            (
                "main/layout.xml",
                &tree(&title(
                    r#"<xfrm><off x="952500" y="476250"/><ext cx="1905000" cy="952500"/></xfrm>"#,
                    "Click to add a title",
                )),
            ),
            (
                "main/_rels/layout.xml.rels",
                r#"<R><Relationship Id="r1" Type="x/slideMaster" Target="master.xml"/></R>"#,
            ),
            ("main/master.xml", &tree("")),
            (
                "main/notes.xml",
                r#"<notes><cSld><spTree><sp><nvSpPr><nvPr><ph type="body"/></nvPr></nvSpPr><txBody><p><r><t>Say it slowly</t></r></p></txBody></sp></spTree></cSld></notes>"#,
            ),
        ],
    );
    let page = answered(&office, "/");
    assert_eq!((office.kind, office.count), (Kind::Slides, 2));
    for wanted in [
        "width:1000.0px;height:500.0px",
        "Late frost",
        "left:100",
        "top:50",
        "<p>Say it slowly</p>",
        "Couldn't read slide",
    ] {
        assert!(page.contains(wanted), "{wanted}");
    }
    assert!(!page.contains("Click to add a title"));
}

#[test]
fn a_book_is_sent_a_piece_at_a_time() {
    let office = opened(
        "xlsx",
        &[
            (
                "main/main.xml",
                &format!(
                    r#"<workbook {NAMES}><sheets><sheet name="Trees" r:id="r1"/></sheets></workbook>"#
                ),
            ),
            (
                "main/_rels/main.xml.rels",
                r#"<R><Relationship Id="r1" Type="x/worksheet" Target="one.xml"/></R>"#,
            ),
            (
                "main/one.xml",
                r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Plum &amp; pear</t></is></c><c r="B1"><f>12*2</f><v>24</v></c></row></sheetData></worksheet>"#,
            ),
        ],
    );
    assert_eq!((office.kind, office.count), (Kind::Sheets, 1));
    assert!(answered(&office, "/").contains("Trees"));
    assert!(!answered(&office, "/").contains("Plum"));
    assert!(answered(&office, "/rows/0/0").contains("Plum &amp; pear"));
    assert_eq!(answered(&office, "/cell/0/0/1"), "=12*2");
    assert_eq!(answered(&office, "/find/plum%20%26"), "0,0,0");
    for missing in ["/rows/3/0", "/rows/x/0", "/media/main/one.xml", "/other"] {
        assert!(office.answer(missing, "").is_none(), "{missing}");
    }
}

#[test]
fn a_file_that_cannot_be_read_says_why() {
    let told = |bytes: &[u8], ending: &str| Office::read(bytes.to_vec(), ending).err().unwrap();
    assert_eq!(told(b"", "docx"), "File is empty");
    assert!(
        told(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1], "xlsx")
            .contains("Password-protected. Open with Excel")
    );
    assert!(told(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1], "doc").contains("can't open .doc files"));
    assert!(told(b"PK\x03\x04 cut off", "pptx").contains("invalid PowerPoint file"));
    assert!(told(&packed(&[("a.txt", "a")]), "docx").contains("Damaged"));
    assert!(is_office(Path::new("C:/a/Plan.DOCX")) && is_office(Path::new("old.xls")));
    assert!(!is_office(Path::new("notes.md")));
}
