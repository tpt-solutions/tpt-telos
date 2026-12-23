//! Automatic FFI bridge generation for tpt-telos (Phase 3, extended in Phase 19).
//!
//! The context router splits a program into Rust-target and Go-target modules.
//! This module generates the glue that lets the two backends call each other
//! *without any hand-written boilerplate*, using a stable C ABI over flat cells:
//!
//!   * every struct parameter is flattened into one C cell per scalar leaf, named
//!     `param_field` and, for nested structs, `param_inner_field` (so `acct.inner.x`
//!     becomes `acct_inner_x`); mutated leaves are passed by pointer,
//!   * an `Int` / `PositiveInt` leaf is an `int64_t` cell,
//!   * a `Float64` leaf is an `IEEE-754` bit pattern in a `uint64_t` cell
//!     (`f64::to_bits` / `math.Float64bits`), so the value round-trips exactly,
//!   * a scalar parameter is a single cell,
//!   * an integer scalar return value is the C function's `int64_t` result.
//!
//! Three artifacts are produced:
//!   1. `telos_ffi.h` -- C prototypes for the Rust exports (what Go calls).
//!   2. `ffi.rs` -- `#[no_mangle]` exports for Rust functions **and** `extern
//!      "C"` imports + safe wrappers for Go functions.
//!   3. `ffi.go` -- cgo wrappers that call the Rust exports **and** `//export`
//!      shims exposing Go functions to Rust.

use std::collections::{BTreeMap, HashMap};

use tpt_telos_parser::ast::*;
use tpt_telos_router::Target;

use crate::{analyze_func, collect_types, go::exported, InputParam, TypeFields};

/// Deepest struct nesting accepted at a boundary. Guards against recursive type definitions.
const MAX_NESTING: usize = 8;

// ---------------------------------------------------------------- data model

/// The scalar kind of one cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `Int` / `PositiveInt`: a 64-bit integer.
    Int,
    /// `Float64`: its IEEE-754 bit pattern, carried in a `u64` cell.
    Float,
}

impl Kind {
    /// The C type of a non-pointer cell.
    fn c_base(self) -> &'static str {
        match self {
            Kind::Int => "int64_t",
            Kind::Float => "uint64_t",
        }
    }

    /// The Rust type of the cell (`i64` or `u64`).
    fn rust_cell(self) -> &'static str {
        match self {
            Kind::Int => "i64",
            Kind::Float => "u64",
        }
    }

    /// The Go type of the value the cell carries.
    fn go_value(self) -> &'static str {
        match self {
            Kind::Int => "int64",
            Kind::Float => "float64",
        }
    }

    /// The cgo C type of the cell.
    fn go_cell(self) -> &'static str {
        match self {
            Kind::Int => "C.int64_t",
            Kind::Float => "C.uint64_t",
        }
    }
}

/// A field of a struct parameter: a scalar leaf, or a nested struct.
#[derive(Debug, Clone)]
enum Field {
    Scalar {
        name: String,
        kind: Kind,
    },
    Struct {
        name: String,
        ty: String,
        fields: Vec<Field>,
    },
}

/// A parameter of an FFI function.
#[derive(Debug, Clone)]
enum Param {
    Scalar {
        name: String,
        kind: Kind,
    },
    Struct {
        name: String,
        ty: String,
        mutated: bool,
        fields: Vec<Field>,
    },
}

/// One flattened C cell: a scalar parameter, or one scalar leaf of a struct parameter.
#[derive(Debug, Clone)]
struct Cell {
    /// The C identifier, e.g. `acct_inner_x`.
    name: String,
    kind: Kind,
    /// Passed by pointer because the callee writes it back.
    pointer: bool,
    /// Field path from the parameter root. Empty for a scalar parameter.
    path: Vec<String>,
}

impl Param {
    fn cells(&self) -> Vec<Cell> {
        match self {
            Param::Scalar { name, kind } => vec![Cell {
                name: name.clone(),
                kind: *kind,
                pointer: false,
                path: Vec::new(),
            }],
            Param::Struct {
                name,
                mutated,
                fields,
                ..
            } => {
                let mut out = Vec::new();
                collect_cells(name, fields, *mutated, &mut Vec::new(), &mut out);
                out
            }
        }
    }
}

fn collect_cells(
    root: &str,
    fields: &[Field],
    pointer: bool,
    path: &mut Vec<String>,
    out: &mut Vec<Cell>,
) {
    for f in fields {
        match f {
            Field::Scalar { name, kind } => {
                path.push(name.clone());
                out.push(Cell {
                    name: cell_name(root, path),
                    kind: *kind,
                    pointer,
                    path: path.clone(),
                });
                path.pop();
            }
            Field::Struct { name, fields, .. } => {
                path.push(name.clone());
                collect_cells(root, fields, pointer, path, out);
                path.pop();
            }
        }
    }
}

/// The C identifier of the cell at `path` under parameter `root`: `root_a_b`.
fn cell_name(root: &str, path: &[String]) -> String {
    if path.is_empty() {
        root.to_string()
    } else {
        format!("{}_{}", root, path.join("_"))
    }
}

/// A single function lifted to the FFI boundary.
struct FfiFunc {
    module: String,
    func: String,
    target: Target,
    params: Vec<Param>,
    returns_scalar: bool,
}

impl FfiFunc {
    fn c_name(&self) -> String {
        format!("telos_{}_{}", self.module, self.func)
    }

    /// Every flattened cell, in call order.
    fn cells(&self) -> Vec<Cell> {
        self.params.iter().flat_map(|p| p.cells()).collect()
    }
}

/// The generated FFI artifacts.
pub struct FfiBridge {
    pub header: String,
    pub rust: String,
    pub go: String,
    pub go_package: String,
}

// ---------------------------------------------------------------- validation

/// Human-readable representation of a type (used in error messages).
fn type_display(ty: &Type) -> String {
    match ty {
        Type::Named(n) => n.clone(),
        Type::Generic(n, args) => {
            let args: Vec<_> = args.iter().map(type_display).collect();
            format!("{}<{}>", n, args.join(", "))
        }
        Type::Tuple(elems) => {
            let elems: Vec<_> = elems.iter().map(type_display).collect();
            format!("({})", elems.join(", "))
        }
        Type::Array(elem, n) => format!("[{}; {}]", type_display(elem), n),
        Type::Slice(elem) => format!("[{}]", type_display(elem)),
    }
}

/// The FFI kind of a scalar type, or `None` if it cannot cross the boundary.
fn scalar_kind(ty: &Type) -> Option<Kind> {
    match ty {
        Type::Named(n) if matches!(n.as_str(), "Int" | "PositiveInt") => Some(Kind::Int),
        Type::Named(n) if n == "Float64" => Some(Kind::Float),
        _ => None,
    }
}

fn unsupported(ty: &Type, what: &str, module: &str, func: &str) -> String {
    format!(
        "FFI boundary: unsupported type {} for {} in '{}::{}' — only integer (`Int`, \
         `PositiveInt`) and `Float64` types, and structs of them, are supported at FFI boundaries",
        type_display(ty),
        what,
        module,
        func
    )
}

/// The fields of struct `ty`, flattened into the boundary's field tree.
fn struct_fields(
    ty: &str,
    types: &TypeFields,
    depth: usize,
    module: &str,
    func: &str,
) -> Result<Vec<Field>, String> {
    if depth > MAX_NESTING {
        return Err(format!(
            "FFI boundary: struct '{ty}' in '{module}::{func}' is nested deeper than \
             {MAX_NESTING} levels (a recursive type cannot cross the boundary)"
        ));
    }
    let fields = types.get(ty).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for (name, fty) in fields {
        let nested = match &fty {
            Type::Named(n) => types
                .get(n)
                .filter(|inner| !inner.is_empty())
                .map(|_| n.clone()),
            _ => None,
        };
        if let Some(sub) = nested {
            out.push(Field::Struct {
                name,
                ty: sub.clone(),
                fields: struct_fields(&sub, types, depth + 1, module, func)?,
            });
        } else {
            let kind = scalar_kind(&fty).ok_or_else(|| {
                unsupported(&fty, &format!("field '{name}' of '{ty}'"), module, func)
            })?;
            out.push(Field::Scalar { name, kind });
        }
    }
    Ok(out)
}

/// Classify every input of `f` for the boundary, rejecting any type that cannot cross it.
fn plan_params(
    f: &Func,
    inputs: &[InputParam],
    types: &TypeFields,
    module: &str,
) -> Result<Vec<Param>, String> {
    let mut params = Vec::new();
    for input in inputs {
        match input {
            InputParam::Scalar { name } => {
                let ty = f
                    .params
                    .iter()
                    .find(|p| &p.name == name)
                    .map(|p| p.ty.clone())
                    .ok_or_else(|| format!("FFI boundary: unknown parameter '{name}'"))?;
                let kind = scalar_kind(&ty).ok_or_else(|| {
                    unsupported(&ty, &format!("parameter '{name}'"), module, &f.name)
                })?;
                params.push(Param::Scalar {
                    name: name.clone(),
                    kind,
                });
            }
            InputParam::Struct {
                name, ty, mutated, ..
            } => {
                params.push(Param::Struct {
                    name: name.clone(),
                    ty: ty.clone(),
                    mutated: *mutated,
                    fields: struct_fields(ty, types, 0, module, &f.name)?,
                });
            }
        }
    }
    Ok(params)
}

// ------------------------------------------------------------------- planning

/// Build the FFI plan from every function in the program.
fn plan(modules: &[Module], bodies: &HashMap<String, Vec<Stmt>>) -> Result<Vec<FfiFunc>, String> {
    let mut funcs = Vec::new();
    for m in modules {
        let mut types: TypeFields = HashMap::new();
        collect_types(m, &mut types);
        let target = tpt_telos_router::route(&m.attributes).target;
        for item in &m.items {
            if let Item::Func(f) = item {
                let stmts = bodies
                    .get(&f.name)
                    .cloned()
                    .unwrap_or_else(|| f.body.clone());
                let analysis = analyze_func(f, &stmts, &types);
                let params = plan_params(f, &analysis.inputs, &types, &m.name)?;
                if let Some(out) = &analysis.scalar_out {
                    // The scalar result crosses as an `int64_t`, so a float result is refused.
                    if let Some(p) = f.params.iter().find(|p| &p.name == out) {
                        if scalar_kind(&p.ty) == Some(Kind::Float) {
                            return Err(format!(
                                "FFI boundary: '{}::{}' returns a Float64 result ('{out}'), which \
                                 cannot cross as an integer; return it through a struct field",
                                m.name, f.name
                            ));
                        }
                    }
                }
                funcs.push(FfiFunc {
                    module: m.name.clone(),
                    func: f.name.clone(),
                    target,
                    params,
                    returns_scalar: analysis.scalar_out.is_some(),
                });
            }
        }
    }
    Ok(funcs)
}

/// Generate the complete FFI bridge for a program.
///
/// Returns `Err` if any parameter type at an FFI-routed boundary is not `Int`,
/// `PositiveInt`, `Float64`, or a struct whose fields are all of those (nested
/// structs included).
pub fn generate_bridge(
    modules: &[Module],
    bodies: &HashMap<String, Vec<Stmt>>,
    go_package: &str,
) -> Result<FfiBridge, String> {
    let funcs = plan(modules, bodies)?;
    Ok(FfiBridge {
        header: gen_header(&funcs),
        rust: gen_rust(&funcs),
        go: gen_go(&funcs, go_package),
        go_package: go_package.to_string(),
    })
}

// ------------------------------------------------------------------ C header

/// The C type of a cell, with `*` for a pointer.
fn c_ty(cell: &Cell) -> String {
    if cell.pointer {
        format!("{}*", cell.kind.c_base())
    } else {
        cell.kind.c_base().to_string()
    }
}

fn gen_header(funcs: &[FfiFunc]) -> String {
    let mut out = String::new();
    out.push_str("/* Generated by tpt-telos. Automatic FFI bridge (C ABI). */\n");
    out.push_str("#ifndef TELOS_FFI_H\n#define TELOS_FFI_H\n\n#include <stdint.h>\n\n");
    out.push_str("/* Rust-generated functions, callable from Go. */\n");
    for f in funcs.iter().filter(|f| f.target == Target::Rust) {
        let ret = if f.returns_scalar { "int64_t" } else { "void" };
        let params = f
            .cells()
            .iter()
            .map(|c| format!("{} {}", c_ty(c), c.name))
            .collect::<Vec<_>>();
        let params = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        out.push_str(&format!("{} {}({});\n", ret, f.c_name(), params));
    }
    out.push_str("\n#endif /* TELOS_FFI_H */\n");
    out
}

// ------------------------------------------------------------------ Rust side

fn gen_rust(funcs: &[FfiFunc]) -> String {
    let mut out = String::new();
    out.push_str("//! Generated by tpt-telos. Automatic FFI bridge (Rust side).\n");
    out.push_str("//! Rust exports use the C ABI so Go can call them; Go functions are\n");
    out.push_str("//! imported and wrapped in safe helpers so Rust can call them.\n");
    out.push_str("#![allow(clippy::missing_safety_doc, unused_unsafe)]\n\n");
    out.push_str("use crate::*;\n\n");

    // Rust exports (callable from Go).
    let rust_funcs: Vec<&FfiFunc> = funcs.iter().filter(|f| f.target == Target::Rust).collect();
    if !rust_funcs.is_empty() {
        out.push_str("// ===== Rust exports (callable from Go) =====\n\n");
        for f in &rust_funcs {
            out.push_str(&gen_rust_export(f));
            out.push('\n');
        }
    }

    // Go imports (callable from Rust).
    let go_funcs: Vec<&FfiFunc> = funcs.iter().filter(|f| f.target == Target::Go).collect();
    if !go_funcs.is_empty() {
        out.push_str("// ===== Go imports (callable from Rust) =====\n\n");
        out.push_str("extern \"C\" {\n");
        for f in &go_funcs {
            let params = f
                .cells()
                .iter()
                .map(|c| format!("{}: {}", c.name, rust_c_ty(c)))
                .collect::<Vec<_>>()
                .join(", ");
            let ret = if f.returns_scalar { " -> i64" } else { "" };
            out.push_str(&format!("    fn {}({}){};\n", f.c_name(), params, ret));
        }
        out.push_str("}\n\n");

        for f in &go_funcs {
            out.push_str(&gen_rust_go_wrapper(f));
            out.push('\n');
        }
    }

    out
}

/// The Rust type of a cell in an `extern "C"` declaration.
fn rust_c_ty(cell: &Cell) -> String {
    if cell.pointer {
        format!("*mut {}", cell.kind.rust_cell())
    } else {
        cell.kind.rust_cell().to_string()
    }
}

/// The value of a cell as a Rust expression of the cell's value type.
fn rust_read(cell: &Cell) -> String {
    let raw = if cell.pointer {
        format!("unsafe {{ *{} }}", cell.name)
    } else {
        cell.name.clone()
    };
    match cell.kind {
        Kind::Int => raw,
        Kind::Float => format!("f64::from_bits({raw})"),
    }
}

/// A Rust struct literal built from the cells of a struct parameter.
fn rust_ctor(ty: &str, fields: &[Field], root: &str, path: &[String], pointer: bool) -> String {
    let inits = fields
        .iter()
        .map(|f| match f {
            Field::Scalar { name, kind } => {
                let mut p = path.to_vec();
                p.push(name.clone());
                let cell = Cell {
                    name: cell_name(root, &p),
                    kind: *kind,
                    pointer,
                    path: p,
                };
                format!("{}: {}", name, rust_read(&cell))
            }
            Field::Struct {
                name,
                ty: sub_ty,
                fields: sub,
            } => {
                let mut p = path.to_vec();
                p.push(name.clone());
                format!("{}: {}", name, rust_ctor(sub_ty, sub, root, &p, pointer))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{} {{ {} }}", ty, inits)
}

/// The Rust expression for a leaf of a struct parameter, read back for write-back.
fn rust_leaf_value(root: &str, cell: &Cell) -> String {
    let path = format!("{}.{}", root, cell.path.join("."));
    match cell.kind {
        Kind::Int => path,
        Kind::Float => format!("{path}.to_bits()"),
    }
}

fn gen_rust_export(f: &FfiFunc) -> String {
    let mut out = String::new();
    let sig_params = f
        .cells()
        .iter()
        .map(|c| format!("{}: {}", c.name, rust_c_ty(c)))
        .collect::<Vec<_>>()
        .join(", ");
    let ret = if f.returns_scalar { " -> i64" } else { "" };

    out.push_str(&format!(
        "#[no_mangle]\npub extern \"C\" fn {}({}){} {{\n",
        f.c_name(),
        sig_params,
        ret
    ));

    // Reconstruct each parameter from its flattened cells.
    let mut call_args = Vec::new();
    for p in &f.params {
        match p {
            Param::Scalar { name, kind } => {
                let cell = Cell {
                    name: name.clone(),
                    kind: *kind,
                    pointer: false,
                    path: Vec::new(),
                };
                call_args.push(rust_read(&cell));
            }
            Param::Struct {
                name,
                ty,
                mutated,
                fields,
            } => {
                let mut_kw = if *mutated { "mut " } else { "" };
                out.push_str(&format!(
                    "    let {}{} = {};\n",
                    mut_kw,
                    name,
                    rust_ctor(ty, fields, name, &[], *mutated)
                ));
                if *mutated {
                    call_args.push(format!("&mut {}", name));
                } else {
                    call_args.push(format!("&{}", name));
                }
            }
        }
    }

    let call = format!("{}({})", f.func, call_args.join(", "));
    if f.returns_scalar {
        out.push_str(&format!("    let __ret = {};\n", call));
    } else {
        out.push_str(&format!("    {};\n", call));
    }

    // Write back mutated struct leaves.
    for p in &f.params {
        if let Param::Struct {
            name,
            mutated: true,
            ..
        } = p
        {
            for cell in p.cells() {
                out.push_str(&format!(
                    "    unsafe {{ *{} = {}; }}\n",
                    cell.name,
                    rust_leaf_value(name, &cell)
                ));
            }
        }
    }

    if f.returns_scalar {
        out.push_str("    __ret\n");
    }
    out.push_str("}\n");
    out
}

fn gen_rust_go_wrapper(f: &FfiFunc) -> String {
    let mut out = String::new();
    let wrapper = format!("call_go_{}", f.func);
    let mut sig_params = Vec::new();
    let mut prelude = Vec::new();
    let mut call_args = Vec::new();
    let mut writebacks = Vec::new();

    for cell in f.cells() {
        let leaf = &cell.name;
        match (cell.pointer, cell.kind) {
            // A value cell: the Rust value goes in, as its C representation.
            (false, Kind::Int) => {
                sig_params.push(format!("{}: i64", leaf));
                call_args.push(leaf.clone());
            }
            (false, Kind::Float) => {
                sig_params.push(format!("{}: f64", leaf));
                call_args.push(format!("{}.to_bits()", leaf));
            }
            // A written cell of integers: pass the caller's storage directly.
            (true, Kind::Int) => {
                sig_params.push(format!("{}: &mut i64", leaf));
                call_args.push(format!("{} as *mut i64", leaf));
            }
            // A written cell of floats: pass a C-typed temporary and copy it back.
            (true, Kind::Float) => {
                sig_params.push(format!("{}: &mut f64", leaf));
                prelude.push(format!(
                    "    let mut __c_{leaf}: u64 = (*{leaf}).to_bits();\n"
                ));
                call_args.push(format!("&mut __c_{leaf}"));
                writebacks.push(format!("    *{leaf} = f64::from_bits(__c_{leaf});\n"));
            }
        }
    }

    let ret = if f.returns_scalar { " -> i64" } else { "" };
    out.push_str(&format!(
        "/// Safe wrapper: call the Go-generated `{}` from Rust.\n",
        f.func
    ));
    out.push_str(&format!(
        "pub fn {}({}){} {{\n",
        wrapper,
        sig_params.join(", "),
        ret
    ));
    for line in &prelude {
        out.push_str(line);
    }
    let call = format!("unsafe {{ {}({}) }}", f.c_name(), call_args.join(", "));
    if f.returns_scalar {
        out.push_str(&format!("    let __ret = {};\n", call));
    } else {
        out.push_str(&format!("    {};\n", call));
    }
    for line in &writebacks {
        out.push_str(line);
    }
    if f.returns_scalar {
        out.push_str("    __ret\n");
    }
    out.push_str("}\n");
    out
}

// -------------------------------------------------------------------- Go side

fn gen_go(funcs: &[FfiFunc], package: &str) -> String {
    let mut out = String::new();
    out.push_str("// Generated by tpt-telos. Automatic FFI bridge (Go side).\n");
    out.push_str("// Go wrappers call the Rust exports via cgo; //export shims expose Go\n");
    out.push_str("// functions to Rust across the same C ABI.\n");
    out.push_str(&format!("package {}\n\n", package));
    out.push_str("/*\n#include <stdint.h>\n#include \"telos_ffi.h\"\n*/\nimport \"C\"\n\n");
    if funcs
        .iter()
        .any(|f| f.cells().iter().any(|c| c.kind == Kind::Float))
    {
        out.push_str("import \"math\"\n\n");
    }

    // Calls into Rust.
    let rust_funcs: Vec<&FfiFunc> = funcs.iter().filter(|f| f.target == Target::Rust).collect();

    // The wrappers name the struct types of Rust-owned parameters. Rust modules' structs
    // are not in the Go service, so the bridge declares them here.
    let mut struct_defs: BTreeMap<String, String> = BTreeMap::new();
    for f in &rust_funcs {
        for p in &f.params {
            if let Param::Struct { ty, fields, .. } = p {
                go_struct_defs(ty, fields, &mut struct_defs);
            }
        }
    }
    if !struct_defs.is_empty() {
        out.push_str("// Rust-owned struct types, named by the wrappers below.\n\n");
        for def in struct_defs.values() {
            out.push_str(def);
            out.push('\n');
        }
    }

    if !rust_funcs.is_empty() {
        out.push_str("// ===== Calls into Rust (cgo) =====\n\n");
        for f in &rust_funcs {
            out.push_str(&gen_go_call_rust(f));
            out.push('\n');
        }
    }

    // Exports to Rust.
    let go_funcs: Vec<&FfiFunc> = funcs.iter().filter(|f| f.target == Target::Go).collect();
    if !go_funcs.is_empty() {
        out.push_str("// ===== Exports to Rust (cgo //export) =====\n\n");
        for f in &go_funcs {
            out.push_str(&gen_go_export(f));
            out.push('\n');
        }
    }

    crate::go::normalize(out)
}

/// Go `type` declarations for a struct and, first, every struct nested in it.
/// `out` is keyed by type name, so each type is declared once.
fn go_struct_defs(ty: &str, fields: &[Field], out: &mut BTreeMap<String, String>) {
    if out.contains_key(ty) {
        return;
    }
    let mut body = String::new();
    for f in fields {
        match f {
            Field::Scalar { name, kind } => {
                body.push_str(&format!("\t{} {}\n", exported(name), kind.go_value()));
            }
            Field::Struct {
                name,
                ty: sub_ty,
                fields: sub,
            } => {
                go_struct_defs(sub_ty, sub, out);
                body.push_str(&format!("\t{} {}\n", exported(name), sub_ty));
            }
        }
    }
    out.insert(
        ty.to_string(),
        format!("type {} struct {{\n{}}}\n", ty, body),
    );
}

/// Go signature params mirroring the safe Go function: `*T`/`T` for structs,
/// `int64`/`float64` for scalars.
fn go_sig_params(f: &FfiFunc) -> Vec<String> {
    f.params
        .iter()
        .map(|p| match p {
            Param::Scalar { name, kind } => format!("{} {}", name, kind.go_value()),
            Param::Struct {
                name, ty, mutated, ..
            } => {
                if *mutated {
                    format!("{} *{}", name, ty)
                } else {
                    format!("{} {}", name, ty)
                }
            }
        })
        .collect()
}

/// The cgo value of a Go expression `x` of the cell's value type.
fn go_to_cell(kind: Kind, x: &str) -> String {
    match kind {
        Kind::Int => format!("C.int64_t({})", x),
        Kind::Float => format!("C.uint64_t(math.Float64bits({}))", x),
    }
}

/// The Go expression of the value held by a cgo cell expression `x`.
fn go_from_cell(kind: Kind, x: &str) -> String {
    match kind {
        Kind::Int => format!("int64({})", x),
        Kind::Float => format!("math.Float64frombits(uint64({}))", x),
    }
}

/// The Go field access path of a leaf: `acct.Inner.X`.
fn go_path(root: &str, path: &[String]) -> String {
    let mut s = root.to_string();
    for p in path {
        s.push('.');
        s.push_str(&exported(p));
    }
    s
}

fn gen_go_call_rust(f: &FfiFunc) -> String {
    let mut out = String::new();
    let wrapper = format!("CallRust{}", exported(&f.func));
    let ret = if f.returns_scalar { " int64" } else { "" };
    out.push_str(&format!(
        "// {} invokes the Rust-generated {} across the FFI boundary.\n",
        wrapper, f.func
    ));
    out.push_str(&format!(
        "func {}({}){} {{\n",
        wrapper,
        go_sig_params(f).join(", "),
        ret
    ));

    // Prepare the C arguments, one per cell.
    let mut c_args = Vec::new();
    let mut writebacks = Vec::new();
    for p in &f.params {
        match p {
            Param::Scalar { name, kind } => c_args.push(go_to_cell(*kind, name)),
            Param::Struct { name, mutated, .. } => {
                for cell in p.cells() {
                    let access = go_path(name, &cell.path);
                    let value = go_to_cell(cell.kind, &access);
                    if *mutated {
                        let local = format!("c_{}", cell.name);
                        out.push_str(&format!("\t{local} := {value}\n"));
                        c_args.push(format!("&{local}"));
                        writebacks.push(format!(
                            "\t{access} = {}\n",
                            go_from_cell(cell.kind, &local)
                        ));
                    } else {
                        c_args.push(value);
                    }
                }
            }
        }
    }

    let call = format!("C.{}({})", f.c_name(), c_args.join(", "));
    if f.returns_scalar {
        out.push_str(&format!("\t__ret := {}\n", call));
    } else {
        out.push_str(&format!("\t{}\n", call));
    }
    for line in &writebacks {
        out.push_str(line);
    }
    if f.returns_scalar {
        out.push_str("\treturn int64(__ret)\n");
    }
    out.push_str("}\n");
    out
}

/// A Go struct literal built from the cgo cells of a struct parameter.
fn go_ctor(ty: &str, fields: &[Field], root: &str, path: &[String], pointer: bool) -> String {
    let inits = fields
        .iter()
        .map(|f| match f {
            Field::Scalar { name, kind } => {
                let mut p = path.to_vec();
                p.push(name.clone());
                let cell = cell_name(root, &p);
                let raw = if pointer { format!("*{cell}") } else { cell };
                format!("{}: {}", exported(name), go_from_cell(*kind, &raw))
            }
            Field::Struct {
                name,
                ty: sub_ty,
                fields: sub,
            } => {
                let mut p = path.to_vec();
                p.push(name.clone());
                format!(
                    "{}: {}",
                    exported(name),
                    go_ctor(sub_ty, sub, root, &p, pointer)
                )
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{}{{{}}}", ty, inits)
}

fn gen_go_export(f: &FfiFunc) -> String {
    let mut out = String::new();
    let sig = f
        .cells()
        .iter()
        .map(|c| {
            let ty = if c.pointer {
                format!("*{}", c.kind.go_cell())
            } else {
                c.kind.go_cell().to_string()
            };
            format!("{} {}", c.name, ty)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let ret = if f.returns_scalar { " C.int64_t" } else { "" };

    out.push_str(&format!("//export {}\n", f.c_name()));
    out.push_str(&format!("func {}({}){} {{\n", f.c_name(), sig, ret));

    // Reconstruct each Go parameter from its cells.
    let mut call_args = Vec::new();
    for p in &f.params {
        match p {
            Param::Scalar { name, kind } => call_args.push(go_from_cell(*kind, name)),
            Param::Struct {
                name,
                ty,
                mutated,
                fields,
            } => {
                out.push_str(&format!(
                    "\t{} := {}\n",
                    name,
                    go_ctor(ty, fields, name, &[], *mutated)
                ));
                if *mutated {
                    call_args.push(format!("&{}", name));
                } else {
                    call_args.push(name.clone());
                }
            }
        }
    }

    let call = format!("{}({})", exported(&f.func), call_args.join(", "));
    if f.returns_scalar {
        out.push_str(&format!("\t__ret := {}\n", call));
    } else {
        out.push_str(&format!("\t{}\n", call));
    }

    // Write back mutated leaves to the caller's pointers.
    for p in &f.params {
        if let Param::Struct {
            name,
            mutated: true,
            ..
        } = p
        {
            for cell in p.cells() {
                let access = go_path(name, &cell.path);
                out.push_str(&format!(
                    "\t*{} = {}\n",
                    cell.name,
                    go_to_cell(cell.kind, &access)
                ));
            }
        }
    }

    if f.returns_scalar {
        out.push_str("\treturn C.int64_t(__ret)\n");
    }
    out.push_str("}\n");
    out
}
