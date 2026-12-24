//! Containers that Windows's compilers wrote (`data/`, from `shaders.hlsl`),
//! containers of our own, and broken ones.

use opos_dxcontainer::*;

const VS: &[u8] = include_bytes!("data/vs.dxbc");
const PS: &[u8] = include_bytes!("data/ps.dxbc");
const GS: &[u8] = include_bytes!("data/gs.dxbc");
const DS: &[u8] = include_bytes!("data/ds.dxbc");
const LOW: &[u8] = include_bytes!("data/low.dxbc");
const DXIL: &[u8] = include_bytes!("data/dxil.dxbc");
const END: &[u8] = include_bytes!("data/end.dxbc");
const ALL: [&[u8]; 7] = [VS, PS, GS, DS, LOW, DXIL, END];

fn elements(s: Signature<'_>) -> Vec<(&str, u32, SystemName, Component, u32, u8)> {
    s.iter().map(|e| (e.name, e.index, e.system(), e.component, e.register, e.mask)).collect()
}

#[test]
fn the_parts_and_the_sum() {
    // The last block with room for both lengths, and without.
    assert!((VS.len() - 20) % 64 < 56 && (END.len() - 20) % 64 >= 56);
    for bytes in ALL {
        let c = Container::read(bytes).unwrap();
        assert_eq!(c.bytes().len(), bytes.len());
        assert!(c.sum_holds());
        // Our own writer gives the same bytes.
        assert_eq!(write(&c.parts().collect::<Vec<_>>()), bytes);
        let mut other = bytes.to_vec();
        *other.last_mut().unwrap() ^= 1;
        assert!(!Container::read(&other).unwrap().sum_holds());
    }
    let names = |b| Container::read(b).unwrap().parts().map(|p| String::from_utf8(p.name.to_vec()).unwrap()).collect::<Vec<_>>();
    assert_eq!(names(VS), ["ISGN", "OSGN", "SHDR"]);
    assert_eq!(names(GS), ["ISGN", "OSG5", "SHEX"]);
    assert_eq!(names(DS), ["ISGN", "PCSG", "OSGN", "SHEX"]);
    assert_eq!(names(LOW), ["ISG1", "OSG1", "SHEX", "SFI0"]);
    assert_eq!(Container::read(LOW).unwrap().features(), 0x10);
    let dxil = Container::read(DXIL).unwrap();
    assert!(dxil.part(names::DXIL).is_some() && dxil.tokens().is_none());
    assert_eq!(Container::read(VS).unwrap().tokens().unwrap()[..4], [0x40, 0, 1, 0]);
}

#[test]
fn signatures() {
    use Component::*;
    use SystemName as S;
    let c = Container::read(PS).unwrap();
    assert_eq!(elements(c.inputs().unwrap()), [("SV_Position", 0, S::Position, F32, 0, 15), ("TEXCOORD", 3, S::None, F32, 1, 3), ("NUMBER", 0, S::None, U32, 2, 1), ("SV_IsFrontFace", 0, S::IsFrontFace, U32, 3, 1)]);
    let out = c.outputs().unwrap();
    assert_eq!(elements(out), [("SV_Target", 1, S::None, F32, 1, 15), ("SV_Depth", 0, S::None, F32, NO_REGISTER, 1)]);
    assert!(out.find("sv_target", 1).unwrap().has_register() && !out.find("SV_DEPTH", 0).unwrap().has_register());
    assert!(out.find("SV_Target", 0).is_none() && c.patch().unwrap().is_empty());

    let streams: Vec<_> = Container::read(GS).unwrap().outputs().unwrap().iter().map(|e| (e.stream, e.name, e.register)).collect();
    assert_eq!(streams, [(0, "SV_Position", 0), (0, "SV_RenderTargetArrayIndex", 1), (1, "TOLD", 0)]);

    let patch = Container::read(DS).unwrap().patch().unwrap();
    assert_eq!(patch.iter().map(|e| e.system()).collect::<Vec<_>>(), [S::TriEdge, S::TriEdge, S::TriEdge, S::TriInside, S::None]);

    let low: Vec<_> = Container::read(LOW).unwrap().inputs().unwrap().iter().map(|e| (e.component, e.precision, e.mask, e.used)).collect();
    assert_eq!(low, [(F32, MinPrecision::Float16, 3, 3), (F32, MinPrecision::Float10, 4, 4), (U32, MinPrecision::Uint16, 1, 1)]);

    let c = Container::read(DXIL).unwrap();
    assert_eq!(c.inputs().unwrap().len(), 4);
    assert_eq!(c.outputs().unwrap().find("SV_Target", 1).unwrap().register, 1);
}

#[test]
fn a_signature_comes_back() {
    for form in [Form::Plain, Form::Streams, Form::Precise] {
        for bytes in ALL {
            let c = Container::read(bytes).unwrap();
            for s in [c.inputs(), c.outputs(), c.patch()] {
                let mut want: Vec<_> = s.unwrap().iter().collect();
                want.iter_mut().filter(|_| form != Form::Precise).for_each(|e| e.precision = MinPrecision::Full);
                want.iter_mut().filter(|_| form == Form::Plain).for_each(|e| e.stream = 0);
                let data = write_signature(form, &want);
                assert_eq!(Signature::read(&data, form).unwrap().iter().collect::<Vec<_>>(), want);
            }
        }
    }
}

#[test]
fn what_is_refused() {
    assert_eq!(Container::read(b"DXB"), Err(Error::NotAContainer));
    assert_eq!(Container::read(b"DXBC"), Err(Error::Short));
    let with = |at: usize, w: u32| {
        let mut b = VS.to_vec();
        b[at..at + 4].copy_from_slice(&w.to_le_bytes());
        b
    };
    assert_eq!(Container::read(&with(20, 2)), Err(Error::Version));
    for (at, w) in [(24, VS.len() as u32 + 1), (24, 31), (28, u32::MAX), (28, 1 << 30), (32, u32::MAX), (32, VS.len() as u32 - 7), (36, u32::MAX - 4)] {
        assert_eq!(Container::read(&with(at, w)), Err(Error::Short), "{at} {w}");
    }
    // Bytes behind the container are nobody's.
    let mut longer = VS.to_vec();
    longer.extend_from_slice(b"more");
    assert!(Container::read(&longer).unwrap().sum_holds());

    let good = write_signature(Form::Plain, &[Element { name: "A", mask: 1, component: Component::F32, ..Default::default() }]);
    let broken = |at: usize, w: u32| {
        let mut b = good.clone();
        b[at..at + 4].copy_from_slice(&w.to_le_bytes());
        matches!(Signature::read(&b, Form::Plain), Err(Error::Signature(_)))
    };
    for (at, w) in [(0, 2), (0, u32::MAX), (4, u32::MAX), (4, 12), (8, u32::MAX), (8, 36), (20, 10), (28, 16), (28, 16 << 8)] {
        assert!(broken(at, w), "{at} {w}");
    }
    assert!(!broken(0, 1));
}

/// Every byte set to a few values, and every shorter length.
#[test]
fn broken_bytes_do_not_panic() {
    let look = |b: &[u8]| {
        if let Ok(c) = Container::read(b) {
            c.parts().for_each(drop);
            for s in [c.inputs(), c.outputs(), c.patch()].into_iter().flatten() {
                assert_eq!(s.iter().count(), s.len());
            }
            let _ = (c.sum_holds(), c.features(), c.tokens());
        }
    };
    for bytes in ALL {
        (0..bytes.len()).for_each(|n| look(&bytes[..n]));
        let mut b = bytes.to_vec();
        for i in 0..b.len() {
            for v in [0, 1, 0x7f, 0x80, 0xff] {
                b[i] = v;
                look(&b);
            }
            b[i] = bytes[i];
        }
    }
}
