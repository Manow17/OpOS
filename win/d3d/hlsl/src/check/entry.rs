//! What a shader is: the profile, the function it begins with, and what the
//! words in `[ ]` in front of that one say.

use super::{Binds, Check, Meaning};
use crate::names::kw;
use crate::report::{Got, Stop};
use crate::tree::{Attribute, Buffer, E, F, Role, V};
use crate::types::{Kind, Scalar, Ty, Type};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use opos_gputypes::Topology;
use opos_gputypes::shader::{Domain, Partition, Primitive, Shape, Stage, Tess, TessOutput};

/// The function a shader begins with, and what goes with it.
pub struct Entry {
    pub function: F,
    /// A hull shader's second one, run once a patch.
    pub patch: Option<F>,
    pub stage: Stage,
    pub model: (u8, u8),
    /// For messages.
    pub profile: Rc<str>,
    pub group: [u32; 3],
    pub early: bool,
    pub flags: u32,
    /// Its lists of control points are still empty.
    pub shape: Shape,
}

impl Entry {
    /// Compiled in Direct3D 9's way: `COLOR` is a target.
    pub fn old(&self) -> bool {
        self.flags & super::COMPATIBLE != 0
    }
}

/// The stage and the model of a profile.
fn read(profile: &str) -> Option<(Stage, (u8, u8))> {
    let (stage, model) = profile.split_once('_')?;
    let stage = match stage {
        "vs" => Stage::Vertex,
        "ps" => Stage::Pixel,
        "gs" => Stage::Geometry,
        "hs" => Stage::Hull,
        "ds" => Stage::Domain,
        "cs" => Stage::Compute,
        _ => return None,
    };
    let model = match model {
        "4_0" => (4, 0),
        "4_1" => (4, 1),
        "5_0" => (5, 0),
        "5_1" => (5, 1),
        _ => return None,
    };
    let more = matches!(stage, Stage::Hull | Stage::Domain);
    (model.0 == 5 || !more).then_some((stage, model))
}

impl Check<'_> {
    pub fn profile(&mut self, profile: &str) -> Got<()> {
        let Some((stage, model)) = read(profile) else {
            return Err(self.report.plain(3506, format_args!("unrecognized compiler target '{profile}'")));
        };
        (self.stage, self.model) = (stage, model);
        Ok(())
    }

    /// The source is read: what the shader is.
    pub fn finish(&mut self) -> Got<Entry> {
        (0..self.p.buffers.len() as u32).for_each(|n| self.lay_out(n));
        if self.report.failed() {
            return Err(Stop);
        }
        let name = self.names.of(self.entry);
        let function = match self.scopes[0].get(&name) {
            Some(Meaning::Functions(all)) => all.iter().copied().find(|&f| self.p.function(f).body.is_some()),
            _ => None,
        };
        let Some(function) = function else {
            let entry = self.entry;
            return Err(self.report.plain(3501, format_args!("'{entry}': entrypoint not found")));
        };
        let mut entry = Entry { function, patch: None, stage: self.stage, model: self.model, profile: self.profile.into(), group: [1; 3], early: false, flags: self.flags, shape: Shape::None };
        self.first_attribute = self.p.function(function).attributes.first().map(|a| a.at);
        self.attributes(function)?;
        self.parameters(function)?;
        match self.stage {
            Stage::Vertex => {}
            Stage::Pixel => entry.early = self.attribute(function, "earlydepthstencil").is_some(),
            Stage::Compute => entry.group = self.group(function)?,
            Stage::Geometry => entry.shape = self.geometry(function)?,
            Stage::Hull => (entry.shape, entry.patch) = self.hull(function)?,
            Stage::Domain => {
                let domain = self.domain(function)?;
                let count = self.patch_points(function, Kind::OutputPatch)?.unwrap_or(1).max(1);
                entry.shape = Shape::Domain { domain, count: count as u8, points: Vec::new() };
            }
        }
        Ok(entry)
    }

    /// `uniform` ones lie in a constant buffer, `$Params`.
    fn parameters(&mut self, f: F) -> Got<()> {
        let all = self.p.function(f).params.clone();
        // Textures and samplers are global ones, whether it says `uniform` or not.
        for &v in &all {
            let var = self.p.var(v);
            let outside = match self.p.types.object_in(var.ty) {
                Some(o) => !o.kind.is_stream() && !matches!(o.kind, Kind::InputPatch | Kind::OutputPatch),
                None => var.uniform && self.p.types.has_objects(var.ty),
            };
            if outside {
                let binds = self.params.iter().find(|p| p.0 == v).map_or_else(Binds::default, |p| p.1.clone());
                self.p.vars[v.0 as usize].role = Role::Resource(self.p.resources.len() as u32);
                self.resources_of(v, &binds, false)?;
            }
        }
        let numbers = |v: V| self.p.var(v).uniform && self.p.types.object_in(self.p.var(v).ty).is_none();
        let members: Vec<_> = all.into_iter().filter(|&v| numbers(v)).collect();
        if members.is_empty() {
            return Ok(());
        }
        let buffer = self.p.buffers.len() as u32;
        for &v in &members {
            self.p.vars[v.0 as usize].role = Role::Constant { buffer, offset: u32::MAX };
        }
        let (name, at) = (self.names.of("$Params"), self.p.function(f).at);
        self.p.buffers.push(Buffer { name, at, texture: false, register: None, members, bytes: 0, count: 1, whole: None });
        self.lay_out(buffer);
        Ok(())
    }

    fn attribute(&self, f: F, name: &str) -> Option<Attribute> {
        self.p.function(f).attributes.iter().find(|a| self.names.str(a.name).eq_ignore_ascii_case(name)).cloned()
    }

    /// Leaves the attributes a function of this stage can have, with the
    /// values they take.
    fn attributes(&mut self, f: F) -> Got<()> {
        let mut good: Vec<Attribute> = Vec::new();
        for a in self.p.function(f).attributes.clone() {
            if let Some(first) = good.iter().find(|b| b.name == a.name) {
                let (at, name) = (first.at, self.names.text(a.name));
                return Err(self.report.error(at, 3524, format_args!("duplicate attribute {name}")));
            }
            if self.known_attribute(&a)? {
                good.push(a);
            }
        }
        self.p.functions[f.0 as usize].attributes = good;
        Ok(())
    }

    fn known_attribute(&mut self, a: &Attribute) -> Got<bool> {
        const ROOT: (&str, &[&str]) = ("RootSignature", &["string"]);
        let valid: &[(&str, &[&str])] = match self.stage {
            Stage::Vertex => &[ROOT],
            Stage::Pixel => &[("earlydepthstencil", &[]), ROOT],
            Stage::Compute => &[("numthreads", &["int", "int", "int"]), ROOT],
            Stage::Geometry => &[("maxvertexcount", &["int"]), ("MaxVertexCount", &["int"]), ("instance", &["int"]), ROOT],
            Stage::Hull => &[("patchconstantfunc", &["string"]), ("domain", &["string"]), ("partitioning", &["string"]), ("outputtopology", &["string"]), ("outputcontrolpoints", &["int"]), ("maxtessfactor", &["float"]), ROOT],
            Stage::Domain => &[("domain", &["string"]), ROOT],
        };
        let text = self.names.text(a.name);
        if let Some(&(_, wanted)) = valid.iter().find(|v| v.0.eq_ignore_ascii_case(&text)) {
            let (n, found) = (wanted.len(), a.values.len());
            if n != found {
                self.report.warning(a.at, 3554, format_args!("can't match attribute {text}, {n} parameter(s) expected, found {found}"))?;
            } else {
                let wrong = wanted.iter().zip(&a.values).position(|(&wanted, &e)| match self.numeric(e) {
                    None => wanted != "string",
                    Some((s, _)) => wanted != if s.is_float() { "float" } else { "int" },
                });
                let Some(k) = wrong else { return Ok(true) };
                self.report.warning(a.at, 3554, format_args!("cannot match attribute {text}, parameter {} is expected to be of type {}", k + 1, wanted[k]))?;
            }
        }
        let words: Vec<&str> = valid.iter().map(|v| v.0).collect();
        let words = words.join(", ");
        self.report.warning(a.at, 3554, format_args!("unknown attribute {text}, or attribute invalid for this statement, valid attributes are: {words}"))?;
        Ok(false)
    }

    /// The whole number an attribute has.
    fn count(&mut self, a: &Attribute, e: E) -> Got<u32> {
        let (at, name) = (self.at(e), self.names.text(a.name));
        match self.whole(e) {
            Some(n) if n >= 0 && self.numeric(e).is_some_and(|n| n.0 != Scalar::Bool) => Ok(n as u32),
            Some(_) => Err(self.report.error(at, 3084, format_args!("cannot match attribute {name}, non-uint parameters found"))),
            None => Err(self.report.error(at, 3084, format_args!("non-literal parameter(s) found for attribute {name}"))),
        }
    }

    /// An attribute is missing: said where the first one is, if there is one.
    fn expected(&mut self, words: &str) -> Stop {
        match self.first_attribute {
            Some(at) => self.report.error(at, 3084, format_args!("{words}")),
            None => self.report.plain(3084, format_args!("{words}")),
        }
    }

    /// The text an attribute has.
    fn word(&self, f: F, name: &str) -> Option<Rc<str>> {
        let e = *self.attribute(f, name)?.values.first()?;
        let text = self.p.expr(e).known.as_ref()?[0];
        Some(self.names.text(crate::names::Name(text as u32)))
    }

    /// One of the words an attribute can have.
    fn choice<T: Copy>(&mut self, f: F, name: &str, what: &str, all: &[(&str, T)]) -> Got<T> {
        let quoted: Vec<_> = all.iter().map(|w| format!("\"{}\"", w.0)).collect();
        let (last, first) = quoted.split_last().map_or((String::new(), String::new()), |(last, first)| (last.clone(), first.join(", ")));
        let Some(word) = self.word(f, name) else {
            return Err(self.expected(&format!("'{name}({what})' attribute expected, where '{what}' is one of {first}, or {last}")));
        };
        match all.iter().find(|w| w.0 == &*word) {
            Some(w) => Ok(w.1),
            None => {
                let at = self.p.function(f).at;
                Err(self.report.error(at, 3657, format_args!("expected {what} parameter to be one of {first}, or {last}, got '{word}'")))
            }
        }
    }

    fn group(&mut self, f: F) -> Got<[u32; 3]> {
        const WANTED: &str = "'numthreads(X,Y,Z)' attribute expected, where 'X,Y,Z' are the dimensions of the thread group";
        let Some(a) = self.attribute(f, "numthreads") else { return Err(self.expected(WANTED)) };
        let mut n = [0; 3];
        for (n, &e) in n.iter_mut().zip(&a.values) {
            *n = match self.count(&a, e) {
                Ok(n) => n,
                Err(stop) if self.whole(e).is_some() => return Err(stop),
                Err(_) => return Err(self.expected(WANTED)),
            };
        }
        let [x, y, z] = n;
        let all = n.iter().fold(1u32, |p, &n| p.saturating_mul(n));
        let most = if self.model.0 >= 5 { 1024 } else { 768 };
        if all < 1 {
            return Err(self.report.error(a.at, 3655, format_args!("the product of the arguments of numthreads({x},{y},{z}) must be at least 1")));
        }
        if z > 64 {
            return Err(self.report.error(a.at, 3655, format_args!("the final dimension specified ({z}) for numthreads must be less than or equal to 64")));
        }
        if all > most {
            return Err(self.report.error(a.at, 3655, format_args!("the product of the arguments of numthreads({x},{y},{z}) must be less than or equal to {most}")));
        }
        Ok(n)
    }

    /// The control points of a patch parameter.
    fn patch_points(&mut self, f: F, kind: Kind) -> Got<Option<u32>> {
        let found = self.p.function(f).params.iter().filter_map(|&v| self.p.types.object(self.p.var(v).ty)).find(|o| o.kind == kind).map(|o| o.count);
        match found {
            Some(n @ 33..) if self.stage != Stage::Geometry => {
                let (profile, what) = (self.profile, if self.stage == Stage::Hull { "control point " } else { "" });
                Err(self.report.plain(4589, format_args!("Maximum {profile} {what}control point count (32) exceeded ({n}).")))
            }
            found => Ok(found),
        }
    }

    fn geometry(&mut self, f: F) -> Got<Shape> {
        let (at, name, profile) = (self.p.function(f).at, self.names.text(self.p.function(f).name), self.profile);
        let most = match self.attribute(f, "maxvertexcount") {
            Some(a) => self.count(&a, a.values[0])?,
            None => return Err(self.report.error(at, 3514, format_args!("'{name}' must have a max vertex count"))),
        };
        if most == 0 {
            return Err(self.report.error(at, 3514, format_args!("'{name}' must have a max vertex count greater then 0")));
        }
        if most > 1024 {
            return Err(self.report.plain(8000, format_args!("D3D11 Internal Compiler Error: Invalid Bytecode: GS output vertex count declaration can't be more than 1024 vertices ({most} specified).")));
        }
        let instances = match self.attribute(f, "instance") {
            Some(_) if self.model.0 < 5 => return Err(self.report.error(at, 3514, format_args!("{profile} does not allow instancing"))),
            Some(a) => match self.count(&a, a.values[0]) {
                Ok(0) => return Err(self.report.error(at, 3514, format_args!("GS instance count must be at least 1"))),
                Ok(n @ 1..=32) => n,
                _ => return Err(self.report.error(at, 3514, format_args!("{profile} only allows up to 32 instances"))),
            },
            None => 1,
        };
        let input = self.primitive(f)?;
        let mut stream = None;
        for v in self.p.function(f).params.clone() {
            let var = self.p.var(v);
            let (ty, at, param) = (var.ty, var.at, self.names.text(var.name));
            let Role::Parameter { takes, gives } = var.role else { continue };
            if let Some(o) = self.p.types.object(ty).filter(|o| o.kind.is_stream()) {
                stream = stream.or(Some(o.kind));
                if !(takes && gives) {
                    let word = if gives { "output" } else { "input" };
                    return Err(self.report.error(at, 3514, format_args!("'{name}': stream {word} parameter '{param}' must be an inout parameter ")));
                }
            } else if gives {
                return Err(self.report.error(at, 3507, format_args!("'{name}': Geometry shaders can't return values, outputs must be written to streams.")));
            }
        }
        if self.p.function(f).ty != Ty::VOID {
            return Err(self.report.error(at, 3507, format_args!("'{name}': Geometry shaders can't return values, outputs must be written to streams.")));
        }
        let output = match stream {
            Some(Kind::LineStream) => Topology::LineStrip,
            Some(Kind::TriangleStream) => Topology::TriangleStrip,
            _ => Topology::Points, // without a stream nothing comes out
        };
        Ok(Shape::Geometry { input, output, most, instances })
    }

    /// What a geometry shader is given.
    fn primitive(&mut self, f: F) -> Got<Primitive> {
        let name = self.names.text(self.p.function(f).name);
        let word = self.p.function(f).primitive;
        if let Some(n) = self.patch_points(f, Kind::InputPatch)? {
            return Ok(Primitive::Patch(n as u8));
        }
        let vertices = self.p.function(f).params.iter().copied().find(|&v| {
            let var = self.p.var(v);
            matches!(var.role, Role::Parameter { gives: false, .. }) && (var.semantic.is_none() || matches!(self.p.types.get(var.ty), Type::Array(..)))
        });
        let (kind, corners) = match word {
            Some(kw::POINT) => (Primitive::Point, 1),
            Some(kw::LINE) => (Primitive::Line, 2),
            Some(kw::TRIANGLE) => (Primitive::Triangle, 3),
            Some(kw::LINEADJ) => (Primitive::LineAdjacent, 4),
            Some(kw::TRIANGLEADJ) => (Primitive::TriangleAdjacent, 6),
            _ => {
                return Err(match vertices {
                    Some(v) => {
                        let (at, param) = (self.p.var(v).at, self.names.text(self.p.var(v).name));
                        self.report.error(at, 3514, format_args!("'{name}': input parameter '{param}' must have a geometry specifier"))
                    }
                    None => self.report.plain(3514, format_args!("'{name}': no input primitive specified, if your shader doesn't require inputs, then define an empty struct and give it the proper primitive type.")),
                });
            }
        };
        if let Some(v) = vertices {
            let (at, word) = (self.p.var(v).at, word.map_or("".into(), |w| self.names.text(w)));
            match self.p.types.get(self.p.var(v).ty) {
                Type::Array(_, n) if n == corners => {}
                Type::Array(..) => return Err(self.report.error(at, 3513, format_args!("array dimension for {word} must be {corners}"))),
                _ => return Err(self.report.error(at, 3513, format_args!("input types for geometry shader must be arrays"))),
            }
        }
        Ok(kind)
    }

    fn domain(&mut self, f: F) -> Got<Domain> {
        self.choice(f, "domain", "domain type", &[("tri", Domain::Triangle), ("quad", Domain::Quad), ("isoline", Domain::Line)])
    }

    fn hull(&mut self, f: F) -> Got<(Shape, Option<F>)> {
        let (at, own) = (self.p.function(f).at, self.names.text(self.p.function(f).name));
        let domain = self.domain(f)?;
        let partition = self.choice(f, "partitioning", "partitioning mode", &[("integer", Partition::Whole), ("pow2", Partition::Pow2), ("fractional_even", Partition::Even), ("fractional_odd", Partition::Odd)])?;
        let output = self.choice(f, "outputtopology", "topology type", &[("point", TessOutput::Point), ("line", TessOutput::Line), ("triangle_cw", TessOutput::Clockwise), ("triangle_ccw", TessOutput::CounterClockwise)])?;
        if domain == Domain::Line && matches!(output, TessOutput::Clockwise | TessOutput::CounterClockwise) {
            return Err(self.report.error(at, 3657, format_args!("'{own}': triangle output topologies are not available with isoline domains")));
        }
        let points = match self.attribute(f, "outputcontrolpoints") {
            Some(a) => self.count(&a, a.values[0])?,
            None => return Err(self.expected("'outputcontrolpoints(count)' attribute expected, where 'count' is the number of control points to emit")),
        };
        if points > 32 {
            let profile = self.profile;
            return Err(self.report.plain(4589, format_args!("Maximum {profile} control point control point count (32) exceeded ({points}).")));
        }
        let most = match self.attribute(f, "maxtessfactor") {
            Some(a) => {
                let e = self.convert(a.at, a.values[0], Ty::FLOAT);
                match self.p.expr(e).known.as_ref().map(|k| f32::from_bits(k[0] as u32)) {
                    Some(n) if (1.0..=64.0).contains(&n) => n,
                    _ => return Err(self.report.error(at, 3657, format_args!("'{own}' max tesselation factor must be in the range [1,64]"))),
                }
            }
            None => 64.0,
        };
        let Some(name) = self.word(f, "patchconstantfunc") else {
            return Err(self.expected("'patchconstantfunc(function name)' attribute expected, where 'function name' is the name of the patch constant value evaluation function"));
        };
        let id = self.names.of(&name);
        let patch = match self.scopes[0].get(&id) {
            Some(Meaning::Functions(all)) => all.iter().copied().find(|&f| self.p.function(f).body.is_some()),
            _ => None,
        };
        let Some(patch) = patch else {
            return Err(self.report.error(at, 3501, format_args!("'{name}': entrypoint not found")));
        };
        let taken = self.patch_points(f, Kind::InputPatch)?;
        for v in self.p.function(patch).params.clone() {
            let (at, Some(o)) = (self.p.var(v).at, self.p.types.object(self.p.var(v).ty)) else { continue };
            if o.kind == Kind::InputPatch && taken.is_some_and(|n| n != o.count) {
                return Err(self.report.error(at, 3659, format_args!("'{name}': Patch constant function must use the same input control point type declared in the control point phase.")));
            }
            if o.kind == Kind::OutputPatch && o.count != points {
                let has = o.count;
                return Err(self.report.error(at, 3659, format_args!("'{name}': Patch constant function's output patch input should have {points} elements, but has {has}.")));
            }
        }
        let input = taken.or(self.patch_points(patch, Kind::InputPatch)?).unwrap_or(1) as u8;
        Ok((Shape::Hull { input, output: points as u8, tess: Tess { domain, partition, output, most } }, Some(patch)))
    }
}
