//! Extraction of verification problems from the AST.
//!
//! For each `func`, we build:
//! * `premises` -- requires, type constraints, entry invariants, frame
//!   axioms, and `mutate state` assignments (which define post-state
//!   variables).
//! * `conclusions` -- `ensures` clauses and invariants that must hold in the
//!   post-state.
//!
//! State variables are named `"<base>.<field>"` in the pre-state and
//! `"<base>.<field>'"` in the post-state. `old(e)` always resolves to the
//! pre-state name.

use crate::ir::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use tpt_telos_parser::ast::*;

/// Per-variable lower and upper bounds derived from premise constraints.
/// `None` means the bound is unknown.
type VarBounds = HashMap<String, (Option<i64>, Option<i64>)>;

type Naming = dyn Fn(&str, &str) -> String;

/// When true, a product of two non-constant expressions is lowered to an exact monomial
/// ([`Linear::product`]) instead of an interval approximation or an error. Set by
/// `telos verify --solver z3`. The default (false) keeps the approximation behaviour.
static EXACT_NONLINEAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Enable or disable exact monomial lowering. See [`EXACT_NONLINEAR`].
pub fn set_exact_nonlinear(on: bool) {
    EXACT_NONLINEAR.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Whether exact monomial lowering is enabled.
pub fn exact_nonlinear() -> bool {
    EXACT_NONLINEAR.load(std::sync::atomic::Ordering::SeqCst)
}

fn pre_field(base: &str, field: &str) -> String {
    format!("{}.{}", base, field)
}

fn post_field(base: &str, field: &str) -> String {
    format!("{}.{}'", base, field)
}

/// Recursively replace bare `Var` identifiers with `Field { base, var }`.
/// Used to specialise a type-level invariant (e.g. `balance >= 0`) for a
/// particular binding (e.g. `from`).
fn instantiate(expr: &Expr, base: &str) -> Expr {
    match expr {
        Expr::Var(v) => Expr::Field {
            base: base.to_string(),
            field: v.clone(),
        },
        Expr::Field { .. } => expr.clone(),
        Expr::Int(_) | Expr::Old(_) => expr.clone(),
        Expr::Unary { op, expr } => Expr::Unary {
            op: *op,
            expr: Box::new(instantiate(expr, base)),
        },
        Expr::Bin { op, lhs, rhs } => Expr::Bin {
            op: *op,
            lhs: Box::new(instantiate(lhs, base)),
            rhs: Box::new(instantiate(rhs, base)),
        },
        // New expression kinds are cloned as-is (they are not lowered to IR
        // constraints; they appear only in codegen or runtime paths).
        other => other.clone(),
    }
}

fn linearize(
    expr: &Expr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Result<Linear, String> {
    match expr {
        Expr::Int(n) => Ok(Linear::constant_only(*n)),
        Expr::Bool(b) => Ok(Linear::constant_only(i64::from(*b))),
        Expr::Var(name) => Ok(Linear::var(&var_fn(name))),
        Expr::Field { base, field } => Ok(Linear::var(&field_fn(base, field))),
        Expr::Old(e) => linearize(e, &|b, f| pre_field(b, f), var_fn),
        Expr::Unary { op, expr } => match op {
            UnOp::Neg => Ok(linearize(expr, field_fn, var_fn)?.neg()),
        },
        Expr::Bin { op, lhs, rhs } => {
            let l = linearize(lhs, field_fn, var_fn)?;
            let r = linearize(rhs, field_fn, var_fn)?;
            match op {
                BinOp::Add => Ok(l.add(&r)),
                BinOp::Sub => Ok(l.sub(&r)),
                BinOp::Mul => {
                    if let Some(k) = as_int(rhs) {
                        Ok(l.scale(k))
                    } else if let Some(k) = as_int(lhs) {
                        Ok(r.scale(k))
                    } else if exact_nonlinear() {
                        Ok(Linear::product(&l, &r))
                    } else {
                        Err("non-linear multiplication is not supported in constraints".into())
                    }
                }
                BinOp::Div => {
                    if let Some(k) = as_int(rhs) {
                        if k == 0 {
                            Err("division by zero".into())
                        } else {
                            Ok(scale_exact(&l, k)?)
                        }
                    } else {
                        Err("division must be by a constant in constraints".into())
                    }
                }
                _ => Err("expected arithmetic expression".into()),
            }
        }
        Expr::Aggregate(a) => aggregate_linear(a, field_fn, var_fn),
        Expr::Index(i) => {
            if let Some(idx) = as_int(&i.index) {
                // Constant index: treat arr[i] as a field access arr.i
                match &*i.receiver {
                    Expr::Field { base, .. } => Ok(Linear::var(&field_fn(base, &idx.to_string()))),
                    Expr::Var(name) => Ok(Linear::var(&var_fn(&format!("{}.{}", name, idx)))),
                    _ => Err("array index receiver must be a field or variable".into()),
                }
            } else {
                Err("non-constant array index in contract is not supported".into())
            }
        }
        // New expression kinds (Call, If, Match, etc.) cannot be lowered to
        // linear arithmetic. They are handled at the codegen level only.
        other => Err(format!(
            "expression `{}` cannot be lowered to linear arithmetic",
            pretty(other)
        )),
    }
}

/// Scan premise constraints to extract per-variable lower and upper bounds.
///
/// Only single-variable constraints with coefficient ±1 are processed; multi-
/// variable constraints are ignored because they don't isolate a single bound.
fn collect_var_bounds(premises: &[Constraint]) -> VarBounds {
    let mut bounds: VarBounds = HashMap::new();
    for Constraint(lin, rel) in premises {
        // A constraint with a monomial does not isolate a bound on its variable.
        if lin.terms.len() != 1 || lin.has_products() {
            continue;
        }
        let (var, coeff) = &lin.terms[0];
        let c = lin.constant;
        // The constraint is `coeff * var + c  rel  0`.
        let (lo_delta, hi_delta): (Option<i64>, Option<i64>) = match (*coeff, rel) {
            // var + c >= 0  →  var >= -c
            (1, Relation::Ge) => (Some(-c), None),
            // var + c > 0   →  var > -c  →  var >= -c + 1 (integers)
            (1, Relation::Gt) => (Some(-c + 1), None),
            // var + c <= 0  →  var <= -c
            (1, Relation::Le) => (None, Some(-c)),
            // var + c < 0   →  var < -c  →  var <= -c - 1
            (1, Relation::Lt) => (None, Some(-c - 1)),
            // -var + c >= 0  →  var <= c
            (-1, Relation::Ge) => (None, Some(c)),
            // -var + c > 0   →  var < c  →  var <= c - 1
            (-1, Relation::Gt) => (None, Some(c - 1)),
            // -var + c <= 0  →  var >= c
            (-1, Relation::Le) => (Some(c), None),
            // -var + c < 0   →  var > c  →  var >= c + 1
            (-1, Relation::Lt) => (Some(c + 1), None),
            // var + c == 0  →  var == -c  (both lo and hi)
            (1, Relation::Eq) => (Some(-c), Some(-c)),
            _ => continue,
        };
        let entry = bounds.entry(var.clone()).or_insert((None, None));
        if let Some(lo) = lo_delta {
            entry.0 = Some(entry.0.map_or(lo, |e: i64| e.max(lo)));
        }
        if let Some(hi) = hi_delta {
            entry.1 = Some(entry.1.map_or(hi, |e: i64| e.min(hi)));
        }
    }
    bounds
}

/// Look up bounds for `var`, falling back to the pre-state version when
/// `var` is a post-state name (ends with `'`). Frame axioms make pre-state
/// bounds valid for unmodified post-state variables.
fn lookup_bounds<'a>(bounds: &'a VarBounds, var: &str) -> Option<&'a (Option<i64>, Option<i64>)> {
    bounds.get(var).or_else(|| {
        if let Some(pre) = var.strip_suffix('\'') {
            bounds.get(pre)
        } else {
            None
        }
    })
}

/// Return the resolved variable name for a simple variable expression, or
/// `None` for complex sub-expressions we cannot name.
fn expr_var_name(
    expr: &Expr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Option<String> {
    match expr {
        Expr::Var(name) => Some(var_fn(name)),
        Expr::Field { base, field } => Some(field_fn(base, field)),
        _ => None,
    }
}

/// Like [`linearize`] but attempts interval-arithmetic bounding for nonlinear
/// products when both operands have known bounds in `bounds`. Sets
/// `*approximated = true` when a product was replaced by its interval bound.
fn linearize_bounded(
    expr: &Expr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
    bounds: &VarBounds,
    approximated: &mut bool,
    prefer_min_corner: bool,
) -> Result<Linear, String> {
    match expr {
        Expr::Int(n) => Ok(Linear::constant_only(*n)),
        Expr::Bool(b) => Ok(Linear::constant_only(i64::from(*b))),
        Expr::Var(name) => Ok(Linear::var(&var_fn(name))),
        Expr::Field { base, field } => Ok(Linear::var(&field_fn(base, field))),
        Expr::Old(e) => linearize_bounded(
            e,
            &|b, f| pre_field(b, f),
            var_fn,
            bounds,
            approximated,
            prefer_min_corner,
        ),
        Expr::Unary { op, expr } => match op {
            UnOp::Neg => Ok(linearize_bounded(
                expr,
                field_fn,
                var_fn,
                bounds,
                approximated,
                prefer_min_corner,
            )?
            .neg()),
        },
        Expr::Bin { op, lhs, rhs } => {
            let l = linearize_bounded(
                lhs,
                field_fn,
                var_fn,
                bounds,
                approximated,
                prefer_min_corner,
            )?;
            let r = linearize_bounded(
                rhs,
                field_fn,
                var_fn,
                bounds,
                approximated,
                prefer_min_corner,
            )?;
            match op {
                BinOp::Add => Ok(l.add(&r)),
                BinOp::Sub => Ok(l.sub(&r)),
                BinOp::Mul => {
                    if let Some(k) = as_int(rhs) {
                        Ok(l.scale(k))
                    } else if let Some(k) = as_int(lhs) {
                        Ok(r.scale(k))
                    } else if exact_nonlinear() {
                        Ok(Linear::product(&l, &r))
                    } else {
                        // Try interval bounding: replace a * b with a constant
                        // derived from the product of their bounds. `prefer_min_corner`
                        // selects min vs max so callers can request both and check both
                        // extremes for soundness (see `to_constraints_bounded_dnf`).
                        let a_name = expr_var_name(lhs, field_fn, var_fn);
                        let b_name = expr_var_name(rhs, field_fn, var_fn);
                        if let (Some(ref a), Some(ref b)) = (a_name, b_name) {
                            let ab = lookup_bounds(bounds, a);
                            let bb = lookup_bounds(bounds, b);
                            if let (
                                Some((Some(a_lo), Some(a_hi))),
                                Some((Some(b_lo), Some(b_hi))),
                            ) = (ab, bb)
                            {
                                let corners = [
                                    a_lo.saturating_mul(*b_lo),
                                    a_lo.saturating_mul(*b_hi),
                                    a_hi.saturating_mul(*b_lo),
                                    a_hi.saturating_mul(*b_hi),
                                ];
                                let product_bound = if prefer_min_corner {
                                    *corners.iter().min().unwrap()
                                } else {
                                    *corners.iter().max().unwrap()
                                };
                                *approximated = true;
                                return Ok(Linear::constant_only(product_bound));
                            }
                        }
                        Err(format!(
                            "non-linear multiplication ({} * {}) cannot be verified; \
                             add `requires` bounds on both variables to enable \
                             interval-bounding approximation",
                            pretty(lhs),
                            pretty(rhs)
                        ))
                    }
                }
                BinOp::Div => {
                    if let Some(k) = as_int(rhs) {
                        if k == 0 {
                            Err("division by zero".into())
                        } else {
                            Ok(scale_exact(&l, k)?)
                        }
                    } else {
                        Err("division must be by a constant in constraints".into())
                    }
                }
                _ => Err("expected arithmetic expression".into()),
            }
        }
        Expr::Aggregate(a) => aggregate_linear(a, field_fn, var_fn),
        Expr::Index(i) => {
            if let Some(idx) = as_int(&i.index) {
                match &*i.receiver {
                    Expr::Field { base, .. } => Ok(Linear::var(&field_fn(base, &idx.to_string()))),
                    Expr::Var(name) => Ok(Linear::var(&var_fn(&format!("{}.{}", name, idx)))),
                    _ => Err("array index receiver must be a field or variable".into()),
                }
            } else {
                Err("non-constant array index in contract is not supported".into())
            }
        }
        // New expression kinds (Call, If, Match, etc.) cannot be lowered to
        // linear arithmetic. They are handled at the codegen level only.
        other => Err(format!(
            "expression `{}` cannot be lowered to linear arithmetic",
            pretty(other)
        )),
    }
}

/// Like [`to_constraints`] but uses [`linearize_bounded`] to handle nonlinear
/// products via interval-arithmetic bounding. Sets `*approximated = true` when
/// any product was replaced by an interval-bounded constant.
fn to_constraints_bounded(
    expr: &Expr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
    bounds: &VarBounds,
    approximated: &mut bool,
) -> Result<Vec<Constraint>, String> {
    match expr {
        Expr::Bool(true) => Ok(vec![]),
        Expr::Bool(false) => Ok(vec![Constraint(Linear::constant_only(1), Relation::Le)]),
        Expr::Bin { op, lhs, rhs } if *op == BinOp::And => {
            let mut out = to_constraints_bounded(lhs, field_fn, var_fn, bounds, approximated)?;
            out.extend(to_constraints_bounded(
                rhs,
                field_fn,
                var_fn,
                bounds,
                approximated,
            )?);
            Ok(out)
        }
        Expr::Bin { op, lhs, rhs } if relation_of(*op).is_some() => {
            let rel = relation_of(*op).unwrap();
            let l = linearize_bounded(lhs, field_fn, var_fn, bounds, approximated, false)?;
            let r = linearize_bounded(rhs, field_fn, var_fn, bounds, approximated, false)?;
            let diff = l.sub(&r);
            Ok(vec![Constraint(diff, rel)])
        }
        _ => Err("expected a boolean constraint (comparison or `&&`)".into()),
    }
}

/// Like [`to_constraints_bounded`] but produces Disjunctive Normal Form: a list
/// of branches, each a conjunction of constraints. `||` creates two branches;
/// `&&` flattens within each branch.
fn to_constraints_bounded_dnf(
    expr: &Expr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
    bounds: &VarBounds,
    approximated: &mut bool,
) -> Result<Vec<Vec<Constraint>>, String> {
    match expr {
        Expr::Bool(b) => Ok(bool_dnf(*b)),
        Expr::Bin { op, lhs, rhs } if *op == BinOp::Or => {
            let left = to_constraints_bounded_dnf(lhs, field_fn, var_fn, bounds, approximated)?;
            let right = to_constraints_bounded_dnf(rhs, field_fn, var_fn, bounds, approximated)?;
            let mut out = left;
            out.extend(right);
            Ok(out)
        }
        Expr::Bin { op, lhs, rhs } if *op == BinOp::And => {
            let left = to_constraints_bounded_dnf(lhs, field_fn, var_fn, bounds, approximated)?;
            let right = to_constraints_bounded_dnf(rhs, field_fn, var_fn, bounds, approximated)?;
            Ok(combine_dnf(&left, &right))
        }
        Expr::Bin { op, lhs, rhs } if relation_of(*op).is_some() => {
            let rel = relation_of(*op).unwrap();
            // Compute the max-corner bound first.
            let mut approx_max = false;
            let l_max = linearize_bounded(lhs, field_fn, var_fn, bounds, &mut approx_max, false)?;
            let r_max = linearize_bounded(rhs, field_fn, var_fn, bounds, &mut approx_max, false)?;
            let diff_max = l_max.sub(&r_max);
            if approx_max {
                // When interval bounding was used, also compute the min-corner bound
                // and include both constraints in the same conjunction. This is sound
                // regardless of the relation direction: for `>=`, the binding check is
                // the min-corner; for `<=`, the binding check is the max-corner.
                let mut approx_min = false;
                let l_min =
                    linearize_bounded(lhs, field_fn, var_fn, bounds, &mut approx_min, true)?;
                let r_min =
                    linearize_bounded(rhs, field_fn, var_fn, bounds, &mut approx_min, true)?;
                let diff_min = l_min.sub(&r_min);
                *approximated = true;
                Ok(vec![vec![
                    Constraint(diff_max, rel.clone()),
                    Constraint(diff_min, rel),
                ]])
            } else {
                Ok(vec![vec![Constraint(diff_max, rel)]])
            }
        }
        _ => Err("expected a boolean constraint (comparison, `&&`, or `||`)".into()),
    }
}

fn as_int(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Int(n) => Some(*n),
        _ => None,
    }
}

fn scale_exact(l: &Linear, k: i64) -> Result<Linear, String> {
    if l.constant % k != 0 {
        return Err("non-integer division in constraint".into());
    }
    let mut terms = Vec::new();
    for (v, c) in &l.terms {
        if c % k != 0 {
            return Err("non-integer division in constraint".into());
        }
        terms.push((v.clone(), c / k));
    }
    let mut products = Vec::new();
    for (a, b, c) in &l.products {
        if c % k != 0 {
            return Err("non-integer division in constraint".into());
        }
        products.push((a.clone(), b.clone(), c / k));
    }
    Ok(Linear {
        terms,
        constant: l.constant / k,
        products,
    })
}

fn relation_of(op: BinOp) -> Option<Relation> {
    match op {
        BinOp::Eq => Some(Relation::Eq),
        BinOp::Ne => Some(Relation::Ne),
        BinOp::Lt => Some(Relation::Lt),
        BinOp::Le => Some(Relation::Le),
        BinOp::Gt => Some(Relation::Gt),
        BinOp::Ge => Some(Relation::Ge),
        _ => None,
    }
}

/// Lower a boolean expression into one or more linear constraints.
/// `&&` is flattened; `||` is rejected (handled at the conclusion level later
/// if ever needed).
fn to_constraints(
    expr: &Expr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Result<Vec<Constraint>, String> {
    let dnf = to_constraints_dnf(expr, field_fn, var_fn)?;
    if dnf.len() == 1 {
        Ok(dnf.into_iter().next().unwrap())
    } else {
        Err("disjunction (`||`) is not allowed in this position".into())
    }
}

/// Lower a boolean expression into Disjunctive Normal Form (DNF): a list of
/// conjunction branches. Each inner `Vec<Constraint>` is one branch (a
/// conjunction of constraints). `||` creates two branches; `&&` flattens
/// within each branch.
fn to_constraints_dnf(
    expr: &Expr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Result<Vec<Vec<Constraint>>, String> {
    match expr {
        Expr::Bool(b) => Ok(bool_dnf(*b)),
        Expr::Bin { op, lhs, rhs } if *op == BinOp::Or => {
            let left = to_constraints_dnf(lhs, field_fn, var_fn)?;
            let right = to_constraints_dnf(rhs, field_fn, var_fn)?;
            let mut out = left;
            out.extend(right);
            Ok(out)
        }
        Expr::Bin { op, lhs, rhs } if *op == BinOp::And => {
            let left = to_constraints_dnf(lhs, field_fn, var_fn)?;
            let right = to_constraints_dnf(rhs, field_fn, var_fn)?;
            Ok(combine_dnf(&left, &right))
        }
        Expr::Bin { op, lhs, rhs } if relation_of(*op).is_some() => {
            let rel = relation_of(*op).unwrap();
            let l = linearize(lhs, field_fn, var_fn)?;
            let r = linearize(rhs, field_fn, var_fn)?;
            let diff = l.sub(&r);
            Ok(vec![vec![Constraint(diff, rel)]])
        }
        Expr::If(i) => {
            // if cond { a } else { b }  =>  (cond && a) || (!cond && b)
            let cond_branch = to_constraints_dnf(&i.condition, field_fn, var_fn)?;
            let then_branch = to_constraints_dnf(&i.then_expr, field_fn, var_fn)?;
            let else_branch = to_constraints_dnf(&i.else_expr, field_fn, var_fn)?;
            let neg_cond = negate_dnf(&cond_branch);
            let mut out = combine_dnf(&cond_branch, &then_branch);
            out.extend(combine_dnf(&neg_cond, &else_branch));
            Ok(out)
        }
        Expr::Match(m) => {
            // match scrutinee { pattern => body, ... }
            // Each arm: (scrutinee == pattern_value) && body.
            // Only Literal patterns can be expressed as linear premises;
            // Wildcard/Var/Constructor arms fall through without a premise.
            let scrutinee_lin = linearize(&m.scrutinee, field_fn, var_fn);
            let mut out = Vec::new();
            // Literals of the arms seen so far. A catch-all arm is taken only when
            // none of them matched, so its premise excludes each of these values.
            let mut earlier_literals: Vec<i64> = Vec::new();
            for arm in &m.arms {
                let arm_branches = to_constraints_dnf(&arm.expr, field_fn, var_fn)?;
                match (&arm.pattern, &scrutinee_lin) {
                    (tpt_telos_parser::ast::Pattern::Literal(n), Ok(s)) => {
                        let diff = s.sub(&Linear::constant_only(*n));
                        let premise_dnf = vec![vec![Constraint(diff, Relation::Eq)]];
                        out.extend(combine_dnf(&premise_dnf, &arm_branches));
                        earlier_literals.push(*n);
                    }
                    (tpt_telos_parser::ast::Pattern::Literal(_), Err(_)) => {
                        out.extend(arm_branches);
                    }
                    (_, Ok(s)) => {
                        // `s != v` for each earlier literal `v`, each side as its own branch.
                        let mut premise_dnf: Vec<Vec<Constraint>> = vec![vec![]];
                        for v in &earlier_literals {
                            let diff = s.sub(&Linear::constant_only(*v));
                            let ne_dnf = vec![
                                vec![Constraint(diff.clone(), Relation::Lt)],
                                vec![Constraint(diff, Relation::Gt)],
                            ];
                            premise_dnf = combine_dnf(&premise_dnf, &ne_dnf);
                        }
                        out.extend(combine_dnf(&premise_dnf, &arm_branches));
                    }
                    (_, Err(_)) => out.extend(arm_branches),
                }
            }
            if out.is_empty() {
                Ok(vec![vec![]])
            } else {
                Ok(out)
            }
        }
        Expr::Forall(f) => {
            // Bounded forall: unroll when domain is a constant range.
            if let Some(domain) = &f.domain {
                match &**domain {
                    Expr::Range { lo, hi } => {
                        let lo_val = eval_const_expr(lo).ok_or_else(|| {
                            format!(
                                "forall range lower bound `{}` must be a constant",
                                pretty(lo)
                            )
                        })?;
                        let hi_val = eval_const_expr(hi).ok_or_else(|| {
                            format!(
                                "forall range upper bound `{}` must be a constant",
                                pretty(hi)
                            )
                        })?;
                        if lo_val >= hi_val {
                            return Ok(vec![vec![]]); // empty range: vacuously true
                        }
                        // Unroll: conjunction of body instantiated for each i in lo..hi
                        let mut combined: Vec<Vec<Constraint>> = vec![vec![]];
                        for i in lo_val..hi_val {
                            let inst = instantiate_forall(f, i);
                            let branch = to_constraints_dnf(&inst, field_fn, var_fn)?;
                            combined = combine_dnf(&combined, &branch);
                        }
                        Ok(combined)
                    }
                    _ => Err(format!(
                        "forall with non-range domain `{}` is not supported in contracts",
                        pretty(domain)
                    )),
                }
            } else {
                Err("forall without domain is not supported in contracts".into())
            }
        }
        // An aggregate is a value, not a proposition: it is lowered by `linearize`
        // when it appears as an operand of a comparison (e.g. `sum(...) == total`).
        Expr::Aggregate(a) => Err(format!(
            "aggregate `{}(...)` is a value; use it in a comparison such as `{}(...) >= 0`",
            a.op.op_name(),
            a.op.op_name()
        )),
        _ => Err("expected a boolean constraint (comparison, `&&`, or `||`)".into()),
    }
}

/// Lower an aggregate over a constant range into a linear expression.
///
/// The single argument must be `forall i: T in lo..hi { body }`, which is unrolled:
/// * `sum`   adds the linearised body for each `i`;
/// * `count` adds 1 for each `i` whose body is a constant predicate that holds
///   (a predicate over symbolic state cannot be counted soundly as linear, so it is
///   rejected rather than approximated);
/// * `min` / `max` are not linear and are rejected with an explicit error.
fn aggregate_linear(
    a: &AggregateExpr,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Result<Linear, String> {
    let name = a.op.op_name();
    let f = match a.args.as_slice() {
        [Expr::Forall(f)] => f,
        _ => {
            return Err(format!(
                "`{name}` expects a single `forall i: T in lo..hi {{ ... }}` argument"
            ))
        }
    };
    let (lo, hi) = match f.domain.as_deref() {
        Some(Expr::Range { lo, hi }) => (lo, hi),
        _ => {
            return Err(format!(
                "`{name}` requires a constant range domain `i in lo..hi`"
            ))
        }
    };
    let lo_val = eval_const_expr(lo).ok_or_else(|| {
        format!(
            "`{name}` range lower bound `{}` must be a constant",
            pretty(lo)
        )
    })?;
    let hi_val = eval_const_expr(hi).ok_or_else(|| {
        format!(
            "`{name}` range upper bound `{}` must be a constant",
            pretty(hi)
        )
    })?;

    let mut total = Linear::constant_only(0);
    for i in lo_val..hi_val {
        let inst = instantiate_forall(f, i);
        match a.op {
            AggregateOp::Sum => total = total.add(&linearize(&inst, field_fn, var_fn)?),
            AggregateOp::Count => match eval_const_bool(&inst) {
                Some(true) => total = total.add(&Linear::constant_only(1)),
                Some(false) => {}
                None => {
                    return Err(format!(
                        "`count` over a non-constant predicate `{}` is not supported in contracts",
                        pretty(&inst)
                    ))
                }
            },
            AggregateOp::Min | AggregateOp::Max => {
                return Err(format!(
                    "`{name}` over a range is not linear and is not supported in contracts"
                ))
            }
        }
    }
    Ok(total)
}

/// Evaluate a predicate built only from integer constants. Returns `None` if any
/// operand is non-constant or the operator is not a comparison / boolean connective.
fn eval_const_bool(expr: &Expr) -> Option<bool> {
    match expr {
        Expr::Bool(b) => Some(*b),
        Expr::Bin {
            op: BinOp::And,
            lhs,
            rhs,
        } => Some(eval_const_bool(lhs)? && eval_const_bool(rhs)?),
        Expr::Bin {
            op: BinOp::Or,
            lhs,
            rhs,
        } => Some(eval_const_bool(lhs)? || eval_const_bool(rhs)?),
        Expr::Bin { op, lhs, rhs } => {
            let l = eval_const_expr(lhs)?;
            let r = eval_const_expr(rhs)?;
            match op {
                BinOp::Eq => Some(l == r),
                BinOp::Ne => Some(l != r),
                BinOp::Lt => Some(l < r),
                BinOp::Le => Some(l <= r),
                BinOp::Gt => Some(l > r),
                BinOp::Ge => Some(l >= r),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Evaluate an expression to a constant integer. Returns `None` for
/// non-constant expressions.
fn eval_const_expr(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Int(n) => Some(*n),
        Expr::Unary {
            op: UnOp::Neg,
            expr,
        } => eval_const_expr(expr).map(|v| -v),
        Expr::Bin { op, lhs, rhs } => {
            let l = eval_const_expr(lhs)?;
            let r = eval_const_expr(rhs)?;
            match op {
                BinOp::Add => Some(l + r),
                BinOp::Sub => Some(l - r),
                BinOp::Mul => Some(l * r),
                BinOp::Div => {
                    if r == 0 {
                        None
                    } else {
                        Some(l / r)
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Instantiate a forall body by replacing the quantified variable with a
/// concrete integer value.
fn instantiate_forall(f: &ForallExpr, value: i64) -> Expr {
    substitute_var(&f.body, &f.var, &Expr::Int(value))
}

/// Replace all occurrences of `var` in `expr` with `replacement`.
fn substitute_var(expr: &Expr, var: &str, replacement: &Expr) -> Expr {
    match expr {
        Expr::Var(v) if v == var => replacement.clone(),
        Expr::Var(_) | Expr::Int(_) | Expr::Field { .. } => expr.clone(),
        Expr::Old(e) => Expr::Old(Box::new(substitute_var(e, var, replacement))),
        Expr::Unary { op, expr } => Expr::Unary {
            op: *op,
            expr: Box::new(substitute_var(expr, var, replacement)),
        },
        Expr::Bin { op, lhs, rhs } => Expr::Bin {
            op: *op,
            lhs: Box::new(substitute_var(lhs, var, replacement)),
            rhs: Box::new(substitute_var(rhs, var, replacement)),
        },
        Expr::Forall(f) => Expr::Forall(ForallExpr {
            var: f.var.clone(),
            var_ty: f.var_ty.clone(),
            domain: f
                .domain
                .as_ref()
                .map(|d| Box::new(substitute_var(d, var, replacement))),
            body: Box::new(substitute_var(&f.body, var, replacement)),
        }),
        Expr::Aggregate(a) => Expr::Aggregate(AggregateExpr {
            op: a.op,
            args: a
                .args
                .iter()
                .map(|e| substitute_var(e, var, replacement))
                .collect(),
        }),
        Expr::Range { lo, hi } => Expr::Range {
            lo: Box::new(substitute_var(lo, var, replacement)),
            hi: Box::new(substitute_var(hi, var, replacement)),
        },
        Expr::Index(i) => Expr::Index(IndexExpr {
            receiver: Box::new(substitute_var(&i.receiver, var, replacement)),
            index: Box::new(substitute_var(&i.index, var, replacement)),
        }),
        other => other.clone(),
    }
}

/// Cartesian product of two DNF forms: every branch in `a` combined with every
/// branch in `b`.
fn combine_dnf(a: &[Vec<Constraint>], b: &[Vec<Constraint>]) -> Vec<Vec<Constraint>> {
    let mut out = Vec::new();
    for a_branch in a {
        for b_branch in b {
            let mut combined = a_branch.clone();
            combined.extend(b_branch.iter().cloned());
            out.push(combined);
        }
    }
    out
}

/// Negate a DNF form using De Morgan's laws:
///   !(A || B || ...) = !A && !B && ...
/// where negating one conjunction [c1, c2, ...] yields [!c1] || [!c2] || ...
/// The result is itself in DNF form (a list of conjunction branches).
fn negate_dnf(dnf: &[Vec<Constraint>]) -> Vec<Vec<Constraint>> {
    // Start with `true` (single empty branch, represents "no constraints").
    let mut result: Vec<Vec<Constraint>> = vec![vec![]];
    for conj_branch in dnf {
        if conj_branch.is_empty() {
            // An empty conjunction is `true`; !(true) = false → empty DNF.
            return vec![];
        }
        // !(c1 && c2 && ...) = !c1 || !c2 || ...
        // Each negated constraint becomes its own single-constraint branch.
        let neg_conj: Vec<Vec<Constraint>> = conj_branch
            .iter()
            .map(|c| vec![Constraint(c.0.clone(), negate_relation(&c.1))])
            .collect();
        // AND the negated conjunction into the accumulated result.
        result = combine_dnf(&result, &neg_conj);
    }
    result
}

/// Rewrite a `requires` clause so that `a != b` atoms become `a < b || a > b`.
///
/// The solver ignores `Ne` premises (it cannot use them as facts without a
/// case split), so a premise `x != 3` would silently contribute nothing and
/// `ensures x != 3` could never be proven from `requires x != 3`. The two forms
/// are equivalent, and `||` in a premise is already split into independent
/// branches, so the rewrite keeps the verification sound and complete for this
/// case. Only the `&&`/`||` structure is traversed; other forms are unchanged.
fn expand_ne_premise(e: &Expr) -> Expr {
    match e {
        Expr::Bin {
            op: BinOp::Ne,
            lhs,
            rhs,
        } => Expr::Bin {
            op: BinOp::Or,
            lhs: Box::new(Expr::Bin {
                op: BinOp::Lt,
                lhs: lhs.clone(),
                rhs: rhs.clone(),
            }),
            rhs: Box::new(Expr::Bin {
                op: BinOp::Gt,
                lhs: lhs.clone(),
                rhs: rhs.clone(),
            }),
        },
        Expr::Bin { op, lhs, rhs } if matches!(op, BinOp::And | BinOp::Or) => Expr::Bin {
            op: *op,
            lhs: Box::new(expand_ne_premise(lhs)),
            rhs: Box::new(expand_ne_premise(rhs)),
        },
        other => other.clone(),
    }
}

/// Negate a single relation as one constraint (`x R y` -> `x (not R) y`).
/// Unlike `solver::negate` (which splits `Eq`'s negation into `Lt || Gt`
/// because the solver needs concrete leaf relations to check unsatisfiability
/// of each disjunct), this uses `Relation::Ne` directly for `Eq`'s negation:
/// the Fourier-Motzkin solver treats `Ne` premises as a no-op (sound but
/// uninformative) rather than a relation it needs to case-split on, so one
/// branch here avoids needlessly doubling the number of body-mutation
/// branches for a plain `if x == y`/`if x != y` condition.
fn negate_relation(rel: &Relation) -> Relation {
    match rel {
        Relation::Eq => Relation::Ne,
        Relation::Ne => Relation::Eq,
        Relation::Le => Relation::Gt,
        Relation::Lt => Relation::Ge,
        Relation::Ge => Relation::Lt,
        Relation::Gt => Relation::Le,
    }
}

/// Rewrite one `if`/`else` guard as a disjunction of constraints the solver can use.
/// The solver drops `!=` premises, so `x != c` becomes `x < c` or `x > c`, one
/// alternative each. Every other relation is a single alternative.
fn ne_alternatives(c: Constraint) -> Vec<Vec<Constraint>> {
    let Constraint(lin, rel) = c;
    match rel {
        Relation::Ne => vec![
            vec![Constraint(lin.clone(), Relation::Lt)],
            vec![Constraint(lin, Relation::Gt)],
        ],
        other => vec![vec![Constraint(lin, other)]],
    }
}

/// Extend each incoming branch once per guard alternative. Branch order is
/// preserved: all alternatives of one incoming branch sit next to each other.
fn guard_branches(incoming: &[BodyBranch], alternatives: &[Vec<Constraint>]) -> Vec<BodyBranch> {
    let mut out = Vec::with_capacity(incoming.len() * alternatives.len());
    for b in incoming {
        for alt in alternatives {
            let mut extra_premises = b.extra_premises.clone();
            extra_premises.extend(alt.iter().cloned());
            out.push(BodyBranch {
                extra_premises,
                mutations: b.mutations.clone(),
                assigned: b.assigned.clone(),
            });
        }
    }
    out
}

/// One branch of a function body's mutation analysis: the extra premises
/// that characterize when this branch is taken (from `if`/`else` guards),
/// the mutation constraints it applies, and the set of fields it assigns.
struct BodyBranch {
    extra_premises: Vec<Constraint>,
    mutations: Vec<Constraint>,
    assigned: HashSet<(String, String)>,
}

/// Recursively collect every field referenced by a function body's
/// statements (assignment targets and values), descending into `if`/`match`
/// arms so frame axioms account for fields touched only in nested branches.
fn collect_body_referenced_fields(body: &[Stmt], out: &mut HashSet<(String, String)>) {
    for stmt in body {
        match stmt {
            Stmt::Expr(e) => collect_fields(e, out),
            Stmt::MutateState(assigns) => {
                for a in assigns {
                    collect_fields(&a.value, out);
                    if let Expr::Field { base, field } = &a.target {
                        out.insert((base.clone(), field.clone()));
                    }
                }
            }
            Stmt::Assign(a) => {
                collect_fields(&a.value, out);
                if let Expr::Field { base, field } = &a.target {
                    out.insert((base.clone(), field.clone()));
                }
            }
            Stmt::If(if_stmt) => {
                collect_body_referenced_fields(&if_stmt.then_body, out);
                if let Some(else_body) = &if_stmt.else_body {
                    collect_body_referenced_fields(else_body, out);
                }
            }
            Stmt::Match(match_stmt) => {
                for arm in &match_stmt.arms {
                    collect_body_referenced_fields(&arm.body, out);
                }
            }
            // `Stmt::Expr` is handled above; `let`/`return` do not touch state.
            Stmt::Let(_) | Stmt::Return(_) => {}
        }
    }
}

/// Analyze a function body's statements into mutation branches. A bare
/// `mutate state`/assignment extends every open branch; a top-level `if`
/// with a single-comparison condition splits into a "then" branch (guarded
/// by the condition) and an "else" branch (guarded by its negation), each
/// recursively analyzed. A `match` splits into one branch per arm, guarded by
/// its literal pattern (see the `Stmt::Match` arm below).
fn process_body_stmts(
    stmts: &[Stmt],
    branches: Vec<BodyBranch>,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Result<Vec<BodyBranch>, String> {
    let mut branches = branches;
    for stmt in stmts {
        match stmt {
            Stmt::MutateState(assigns) => {
                for a in assigns {
                    let c = assign_constraint(a, field_fn, var_fn)?;
                    let field = match &a.target {
                        Expr::Field { base, field } => Some((base.clone(), field.clone())),
                        _ => None,
                    };
                    check_not_reassigned(&branches, &field, a)?;
                    for b in &mut branches {
                        b.mutations.push(c.clone());
                        if let Some(f) = &field {
                            b.assigned.insert(f.clone());
                        }
                    }
                }
            }
            Stmt::Assign(a) => {
                let c = assign_constraint(a, field_fn, var_fn)?;
                let field = match &a.target {
                    Expr::Field { base, field } => Some((base.clone(), field.clone())),
                    _ => None,
                };
                check_not_reassigned(&branches, &field, a)?;
                for b in &mut branches {
                    b.mutations.push(c.clone());
                    if let Some(f) = &field {
                        b.assigned.insert(f.clone());
                    }
                }
            }
            Stmt::If(if_stmt) => {
                let (diff, rel) = match &if_stmt.condition {
                    Expr::Bin { op, lhs, rhs } if relation_of(*op).is_some() => {
                        let rel = relation_of(*op).unwrap();
                        let l = linearize(lhs, field_fn, var_fn)?;
                        let r = linearize(rhs, field_fn, var_fn)?;
                        (l.sub(&r), rel)
                    }
                    other => {
                        return Err(format!(
                            "`if` inside a function body must have a single comparison \
                             condition (found `{}`); compound (`&&`/`||`) conditions are not \
                             yet supported here",
                            pretty(other)
                        ));
                    }
                };
                let not_rel = negate_relation(&rel);
                let cond_c = Constraint(diff.clone(), rel);
                let not_cond_c = Constraint(diff.clone(), not_rel);

                // Each guard may expand into several alternatives (a `!=` guard
                // becomes `< ` or `>`), and every alternative is its own branch.
                let mut then_branches: Vec<BodyBranch> =
                    guard_branches(&branches, &ne_alternatives(cond_c));
                then_branches =
                    process_body_stmts(&if_stmt.then_body, then_branches, field_fn, var_fn)?;

                let else_branches: Vec<BodyBranch> =
                    guard_branches(&branches, &ne_alternatives(not_cond_c));
                let else_branches = process_body_stmts(
                    if_stmt.else_body.as_deref().unwrap_or(&[]),
                    else_branches,
                    field_fn,
                    var_fn,
                )?;

                then_branches.extend(else_branches);
                branches = then_branches;
            }
            Stmt::Match(match_stmt) => {
                // Each arm becomes its own branch. Arm `i` is taken when the scrutinee
                // equals its literal and no earlier literal arm matched; `_` is taken
                // when no earlier literal did. Values no arm covers take an implicit
                // fall-through branch that mutates nothing.
                //
                // Earlier arms are excluded with `!=` premises. The solver drops `!=`
                // premises (see `to_inequalities`), so an arm is verified under a weaker
                // assumption than it could be: this can only reject a valid program,
                // never accept an invalid one.
                let scrutinee =
                    linearize(&match_stmt.scrutinee, field_fn, var_fn).map_err(|e| {
                        format!(
                            "`match {}` scrutinee must be linear when an arm mutates state: {e}",
                            pretty(&match_stmt.scrutinee)
                        )
                    })?;
                let mut out: Vec<BodyBranch> = Vec::new();
                let mut earlier: Vec<Constraint> = Vec::new();
                let mut has_catch_all = false;
                for arm in &match_stmt.arms {
                    // `None` is the `_` catch-all, which is taken whenever no earlier arm was.
                    let guard = match &arm.pattern {
                        Pattern::Literal(n) => Some(Constraint(
                            scrutinee.sub(&Linear::constant_only(*n)),
                            Relation::Eq,
                        )),
                        Pattern::Wildcard => None,
                        _ => {
                            return Err(format!(
                                "`match {}` with a state-mutating arm supports only integer \
                                 literal and `_` patterns",
                                pretty(&match_stmt.scrutinee)
                            ))
                        }
                    };
                    let mut arm_premises = earlier.clone();
                    if let Some(g) = &guard {
                        arm_premises.push(g.clone());
                    }
                    let arm_branches: Vec<BodyBranch> = branches
                        .iter()
                        .map(|b| {
                            let mut p = b.extra_premises.clone();
                            p.extend(arm_premises.iter().cloned());
                            BodyBranch {
                                extra_premises: p,
                                mutations: b.mutations.clone(),
                                assigned: b.assigned.clone(),
                            }
                        })
                        .collect();
                    out.extend(process_body_stmts(
                        &arm.body,
                        arm_branches,
                        field_fn,
                        var_fn,
                    )?);
                    match guard {
                        Some(Constraint(diff, _)) => {
                            earlier.push(Constraint(diff, Relation::Ne));
                        }
                        None => {
                            has_catch_all = true;
                            break;
                        }
                    }
                }
                if !has_catch_all {
                    out.extend(branches.iter().map(|b| {
                        let mut p = b.extra_premises.clone();
                        p.extend(earlier.iter().cloned());
                        BodyBranch {
                            extra_premises: p,
                            mutations: b.mutations.clone(),
                            assigned: b.assigned.clone(),
                        }
                    }));
                }
                branches = out;
            }
            // A bare expression has no effect on state.
            Stmt::Let(_) | Stmt::Return(_) | Stmt::Expr(_) => {}
        }
    }
    Ok(branches)
}

/// Reject a field that is assigned more than once on one path.
///
/// Each assignment is lowered to `post == value` on the same post-state variable. Two
/// assignments to one field therefore give two equations on that variable. When their values
/// differ, the premises are unsatisfiable, and every conclusion then passes vacuously. Telos
/// does not define a sequential meaning for a second assignment, so the sound behaviour is to
/// refuse the program rather than verify it.
fn check_not_reassigned(
    branches: &[BodyBranch],
    field: &Option<(String, String)>,
    a: &Assign,
) -> Result<(), String> {
    if let Some(f) = field {
        if branches.iter().any(|b| b.assigned.contains(f)) {
            return Err(format!(
                "field `{}.{}` is assigned more than once on one path (`{}`); each field may be                  assigned at most once per path, because a repeated assignment is not verified                  soundly",
                f.0,
                f.1,
                pretty(&a.target)
            ));
        }
    }
    Ok(())
}

fn assign_constraint(
    a: &Assign,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Result<Constraint, String> {
    match &a.target {
        Expr::Field { base, field } => {
            let post = Linear::var(&post_field(base, field));
            let pre = Linear::var(&pre_field(base, field));
            let value = linearize(&a.value, field_fn, var_fn)?;
            let (terms, rel) = match a.op {
                AssignOp::Set => (post.sub(&value), Relation::Eq),
                AssignOp::Add => (post.sub(&pre).sub(&value), Relation::Eq),
                AssignOp::Sub => (post.sub(&pre).add(&value), Relation::Eq),
            };
            Ok(Constraint(terms, rel))
        }
        // Bare local variables (e.g. a scalar `ensures out == ...` output bound
        // by `out = ...;`) have no pre/post-state distinction in this IR — they
        // resolve through the same `var_fn` identity naming used for `ensures`
        // conclusions, so a plain `=` just binds that symbol directly.
        Expr::Var(name) if a.op == AssignOp::Set => {
            let target = Linear::var(&var_fn(name));
            let value = linearize(&a.value, field_fn, var_fn)?;
            Ok(Constraint(target.sub(&value), Relation::Eq))
        }
        Expr::Var(name) => Err(format!(
            "compound assignment ('+='/'-=') to local variable '{}' is not supported; use '='",
            name
        )),
        other => Err(format!(
            "assignment target must be a field or local variable, found {:?}",
            other
        )),
    }
}

/// Collect every `Field { base, field }` referenced in an expression.
fn collect_fields(expr: &Expr, out: &mut HashSet<(String, String)>) {
    match expr {
        Expr::Field { base, field } => {
            out.insert((base.clone(), field.clone()));
        }
        Expr::Old(e) => collect_fields(e, out),
        Expr::Unary { expr, .. } => collect_fields(expr, out),
        Expr::Bin { lhs, rhs, .. } => {
            collect_fields(lhs, out);
            collect_fields(rhs, out);
        }
        Expr::Index(i) => {
            collect_fields(&i.receiver, out);
            collect_fields(&i.index, out);
        }
        Expr::Call(c) => {
            for a in &c.args {
                collect_fields(a, out);
            }
        }
        Expr::MethodCall(m) => {
            collect_fields(&m.receiver, out);
            for a in &m.args {
                collect_fields(a, out);
            }
        }
        Expr::If(i) => {
            collect_fields(&i.condition, out);
            collect_fields(&i.then_expr, out);
            collect_fields(&i.else_expr, out);
        }
        Expr::Match(m) => {
            collect_fields(&m.scrutinee, out);
            for a in &m.arms {
                collect_fields(&a.expr, out);
            }
        }
        _ => {}
    }
}

/// DNF of a boolean literal: `true` is the empty conjunction (always holds);
/// `false` is one branch containing the unsatisfiable constraint `1 <= 0`.
fn bool_dnf(value: bool) -> Vec<Vec<Constraint>> {
    if value {
        vec![vec![]]
    } else {
        vec![vec![Constraint(Linear::constant_only(1), Relation::Le)]]
    }
}

fn pretty(expr: &Expr) -> String {
    match expr {
        Expr::Int(n) => n.to_string(),
        Expr::Bool(b) => b.to_string(),
        Expr::Var(v) => v.clone(),
        Expr::Field { base, field } => format!("{}.{}", base, field),
        Expr::Old(e) => format!("old({})", pretty(e)),
        Expr::Unary { op, expr } => match op {
            UnOp::Neg => format!("-{}", pretty(expr)),
        },
        Expr::Bin { op, lhs, rhs } => {
            let s = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::And => "&&",
                BinOp::Or => "||",
            };
            format!("{} {} {}", pretty(lhs), s, pretty(rhs))
        }
        Expr::Call(c) => {
            let args: Vec<_> = c.args.iter().map(pretty).collect();
            format!("{}({})", c.func, args.join(", "))
        }
        Expr::MethodCall(m) => {
            let args: Vec<_> = m.args.iter().map(pretty).collect();
            format!("{}.{}({})", pretty(&m.receiver), m.method, args.join(", "))
        }
        Expr::Index(i) => format!("{}[{}]", pretty(&i.receiver), pretty(&i.index)),
        Expr::If(i) => format!(
            "if {} {{ {} }} else {{ {} }}",
            pretty(&i.condition),
            pretty(&i.then_expr),
            pretty(&i.else_expr)
        ),
        Expr::Match(m) => {
            let arms: Vec<_> = m
                .arms
                .iter()
                .map(|a| format!("... => {}", pretty(&a.expr)))
                .collect();
            format!("match {} {{ {} }}", pretty(&m.scrutinee), arms.join(", "))
        }
        Expr::Try(e) => format!("{}?", pretty(e)),
        Expr::Forall(f) => format!(
            "forall {}: {} {{ {} }}",
            f.var,
            f.var_ty.name(),
            pretty(&f.body)
        ),
        Expr::Aggregate(a) => {
            let args: Vec<_> = a.args.iter().map(pretty).collect();
            let op = match a.op {
                AggregateOp::Sum => "sum",
                AggregateOp::Min => "min",
                AggregateOp::Max => "max",
                AggregateOp::Count => "count",
            };
            format!("{}({})", op, args.join(", "))
        }
        Expr::Range { lo, hi } => format!("{}..{}", pretty(lo), pretty(hi)),
    }
}

/// Extract all verification problems from a parsed program.
///
/// # Examples
///
/// ```
/// use tpt_telos_parser::parse;
/// use tpt_telos_ir::extract;
///
/// let src = r#"
///     module Bank {
///         invariant Wallet { balance >= 0 }
///
///         func deposit(w: Wallet, amount: PositiveInt)
///             requires amount > 0
///             ensures w.balance == old(w.balance) + amount
///         { mutate state { w.balance += amount } }
///     }
/// "#;
///
/// let modules = parse(src).unwrap();
/// let problems = extract(&modules).unwrap();
///
/// assert_eq!(problems.len(), 1);
/// assert_eq!(problems[0].func_name, "deposit");
/// // Premises include the requires clause and the entry invariant.
/// assert!(!problems[0].premises.is_empty());
/// // Conclusions include the ensures clause and the exit invariant.
/// assert!(!problems[0].conclusions.is_empty());
/// ```
/// Resolve `x.len()` in function contracts to the declared length of the fixed-size
/// array `x`, so `arr.len() == N` lowers to an ordinary comparison against a constant.
///
/// `x` is either a parameter typed `[T; N]` or a field of a parameter whose struct
/// declares the field as `[T; N]` (`p.payload.len()`). The length of a slice `[T]`
/// is not known statically, so `len()` on it is rejected rather than guessed.
fn resolve_array_lengths(modules: &[Module]) -> Result<Vec<Module>, String> {
    let struct_fields: HashMap<String, Vec<FieldDef>> = modules
        .iter()
        .flat_map(|m| m.items.iter())
        .filter_map(|item| match item {
            Item::Struct(s) => Some((s.name.clone(), s.fields.clone())),
            _ => None,
        })
        .collect();

    let mut out = modules.to_vec();
    for module in &mut out {
        for item in &mut module.items {
            let Item::Func(f) = item else { continue };
            // What `path.len()` means in this function's contracts: a constant for a
            // fixed-size array, or the symbolic length variable for a slice parameter.
            let mut lengths: HashMap<String, Expr> = HashMap::new();
            // Facts about the parameters' lengths, conjoined to `requires`. Every array
            // parameter's length variable is pinned, so a call site can pass it on (see
            // `collect_call_ensures`); a slice length is also non-negative.
            let mut length_facts: Vec<Expr> = Vec::new();
            for p in &f.params {
                match &p.ty {
                    Type::Array(_, n) => {
                        lengths.insert(p.name.clone(), Expr::Int(*n as i64));
                        length_facts.push(len_fact(&p.name, BinOp::Eq, *n as i64));
                    }
                    Type::Slice(_) => {
                        lengths.insert(p.name.clone(), Expr::Var(len_symbol(&p.name)));
                        length_facts.push(len_fact(&p.name, BinOp::Ge, 0));
                    }
                    Type::Named(sname) => {
                        for fd in struct_fields.get(sname).into_iter().flatten() {
                            if let Type::Array(_, n) = &fd.ty {
                                lengths.insert(
                                    format!("{}.{}", p.name, fd.name),
                                    Expr::Int(*n as i64),
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            for e in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
                *e = resolve_len_expr(e, &lengths)?;
            }
            f.requires.extend(length_facts);
        }
    }
    Ok(out)
}

/// One obligation per constant index into a slice parameter that appears in `constraints`.
///
/// A lowered `xs[k]` is the variable `xs.k`, so a variable of that form whose base is a slice
/// parameter needs `xs#len >= k + 1`. Each distinct `(slice, k)` yields one conclusion.
fn slice_index_obligations<'a>(
    constraints: impl Iterator<Item = &'a Constraint>,
    slices: &HashSet<String>,
    location: Span,
) -> Vec<Conclusion> {
    let mut accesses: std::collections::BTreeSet<(String, i64)> = Default::default();
    for Constraint(lin, _) in constraints {
        for (name, _) in &lin.terms {
            let Some((base, index)) = name.rsplit_once('.') else {
                continue;
            };
            if !slices.contains(base) {
                continue;
            }
            if let Ok(k) = index.parse::<i64>() {
                accesses.insert((base.to_string(), k));
            }
        }
    }
    accesses
        .into_iter()
        .map(|(base, k)| Conclusion {
            description: format!(
                "index `{base}[{k}]` is within the slice (length >= {})",
                k + 1
            ),
            constraint: Constraint(
                Linear::var(&len_symbol(&base)).sub(&Linear::constant_only(k + 1)),
                Relation::Ge,
            ),
            is_ensures: false,
            is_approximation: false,
            location,
            or_group: None,
            or_branch: None,
        })
        .collect()
}

/// The largest number of values a symbolic index may range over. A clause is split into one
/// case per value, and each `!=` guard adds branches to the DNF, so the cost grows quickly.
const SYMBOLIC_INDEX_CAP: i64 = 8;

/// Rewrite symbolic indices `arr[i]` in `requires` clauses, for an `Int` parameter `i` that
/// `requires` bounds to a range of at most [`SYMBOLIC_INDEX_CAP`] values.
///
/// A premise `E` that indexes with `i` becomes `AND over k in lo..hi of (i != k || E[i := k])`.
/// This is exact for premises, since each premise branch is a separate case. Ensures are not
/// rewritten here: a disjunction in a conclusion would only be checked as "some branch holds",
/// which refutes true claims, so ensures are split per value by [`ensures_index_cases`] instead.
/// Indices with no bounds, or over the cap, are left alone so lowering still rejects them with
/// "non-constant array index".
fn expand_symbolic_indices(modules: &[Module]) -> Vec<Module> {
    let mut out = modules.to_vec();
    for module in &mut out {
        for item in &mut module.items {
            let Item::Func(f) = item else { continue };
            let bounds = int_param_bounds(f);
            if bounds.is_empty() {
                continue;
            }
            // Ensures are not rewritten here: they are split per value by `ensures_index_cases`.
            // Only conjuncts that index with a bounded variable are rewritten; the bound facts
            // themselves are kept, because `ensures_index_cases` reads them back.
            for clause in f.requires.iter_mut() {
                let conjuncts: Vec<Expr> = {
                    let mut parts = Vec::new();
                    flatten_and(clause, &mut parts);
                    parts.into_iter().cloned().collect()
                };
                let rewritten: Vec<Expr> = conjuncts
                    .into_iter()
                    .map(|mut part| {
                        for (var, (lo, hi)) in &bounds {
                            if hi.saturating_sub(*lo) <= SYMBOLIC_INDEX_CAP
                                && contains_index_of(&part, var)
                            {
                                part = split_on_index(&part, var, *lo, *hi);
                            }
                        }
                        part
                    })
                    .collect();
                *clause = rewritten
                    .into_iter()
                    .reduce(|acc, part| Expr::Bin {
                        op: BinOp::And,
                        lhs: Box::new(acc),
                        rhs: Box::new(part),
                    })
                    .expect("a requires clause has at least one conjunct");
            }
        }
    }
    out
}

/// The constant range `[lo, hi)` that the top-level `requires` conjuncts give each `Int`
/// parameter, when both a lower and an upper bound are present.
fn int_param_bounds(f: &Func) -> HashMap<String, (i64, i64)> {
    let ints: HashSet<&str> = f
        .params
        .iter()
        .filter(|p| p.ty.name() == "Int")
        .map(|p| p.name.as_str())
        .collect();
    let mut conjuncts: Vec<&Expr> = Vec::new();
    for r in &f.requires {
        flatten_and(r, &mut conjuncts);
    }
    let mut lo: HashMap<String, i64> = HashMap::new();
    let mut hi: HashMap<String, i64> = HashMap::new();
    for c in conjuncts {
        let Expr::Bin { op, lhs, rhs } = c else {
            continue;
        };
        // Normalise to `var OP constant`.
        let (var, op, k) = match (&**lhs, &**rhs) {
            (Expr::Var(v), Expr::Int(k)) => (v.as_str(), *op, *k),
            (Expr::Int(k), Expr::Var(v)) => (v.as_str(), flip_comparison(*op), *k),
            _ => continue,
        };
        if !ints.contains(var) {
            continue;
        }
        let raise = |m: &mut HashMap<String, i64>, to: i64| {
            let e = m.entry(var.to_string()).or_insert(to);
            *e = (*e).max(to);
        };
        let lower = |m: &mut HashMap<String, i64>, to: i64| {
            let e = m.entry(var.to_string()).or_insert(to);
            *e = (*e).min(to);
        };
        // `k + 1` can overflow at the extreme of the range. Dropping that bound either removes
        // the range (so nothing is expanded and lowering rejects the index) or widens it (so more
        // cases are checked). Both are stricter than the source, never a false pass.
        let k_plus_one = k.checked_add(1);
        match op {
            BinOp::Ge => raise(&mut lo, k),
            BinOp::Gt => {
                if let Some(v) = k_plus_one {
                    raise(&mut lo, v);
                }
            }
            BinOp::Le => {
                if let Some(v) = k_plus_one {
                    lower(&mut hi, v);
                }
            }
            BinOp::Lt => lower(&mut hi, k),
            BinOp::Eq => {
                raise(&mut lo, k);
                if let Some(v) = k_plus_one {
                    lower(&mut hi, v);
                }
            }
            _ => {}
        }
    }
    lo.into_iter()
        .filter_map(|(v, l)| hi.get(&v).map(|h| (v, (l, *h))))
        .filter(|(_, (l, h))| h > l && h.saturating_sub(*l) <= SYMBOLIC_INDEX_CAP)
        .collect()
}

/// Flip a comparison so that `c op v` reads as `v flip(op) c`.
fn flip_comparison(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        other => other,
    }
}

/// Push each conjunct of a `&&` tree onto `out`.
fn flatten_and<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match e {
        Expr::Bin {
            op: BinOp::And,
            lhs,
            rhs,
        } => {
            flatten_and(lhs, out);
            flatten_and(rhs, out);
        }
        other => out.push(other),
    }
}

/// Whether `e` contains an index `_[var]` whose index is exactly the variable `var`.
fn contains_index_of(e: &Expr, var: &str) -> bool {
    let go = |x: &Expr| contains_index_of(x, var);
    match e {
        Expr::Index(i) => matches!(&*i.index, Expr::Var(v) if v == var) || go(&i.receiver),
        Expr::Old(x) | Expr::Unary { expr: x, .. } => go(x),
        Expr::Bin { lhs, rhs, .. } => go(lhs) || go(rhs),
        Expr::Call(c) => c.args.iter().any(go),
        Expr::MethodCall(m) => go(&m.receiver) || m.args.iter().any(go),
        Expr::Aggregate(a) => a.args.iter().any(go),
        // Other forms are left alone: if they hide a symbolic index, lowering rejects it.
        _ => false,
    }
}

/// The most index cases one function's ensures may split into. Beyond this the index is left
/// symbolic and lowering rejects it, rather than verifying a very large case analysis.
const SYMBOLIC_CASE_CAP: usize = 64;

/// The value assignments the ensures of `f` are verified under, one problem per assignment.
///
/// Each index variable the ensures use with a bounded range contributes one dimension; the
/// result is their Cartesian product. A problem for assignment `{i: k}` assumes `i == k` and
/// states the ensures with `i` replaced by `k`, so no disjunction is left for the solver to
/// case-split. With no symbolic index this is a single empty assignment.
fn ensures_index_cases(f: &Func) -> Vec<Vec<(String, i64)>> {
    let mut vars: Vec<(String, (i64, i64))> = int_param_bounds(f)
        .into_iter()
        .filter(|(v, _)| f.ensures.iter().any(|e| contains_index_of(e, v)))
        .collect();
    vars.sort();
    let mut cases: Vec<Vec<(String, i64)>> = vec![Vec::new()];
    for (var, (lo, hi)) in vars {
        if cases.len().saturating_mul((hi - lo) as usize) > SYMBOLIC_CASE_CAP {
            // Too many cases: leave the index symbolic so lowering rejects it.
            return vec![Vec::new()];
        }
        cases = cases
            .iter()
            .flat_map(|case| {
                (lo..hi).map({
                    let var = var.clone();
                    move |k| {
                        let mut next = case.clone();
                        next.push((var.clone(), k));
                        next
                    }
                })
            })
            .collect();
    }
    cases
}

/// `AND over k in lo..hi of (var != k || e[var := k])`, see [`expand_symbolic_indices`].
fn split_on_index(e: &Expr, var: &str, lo: i64, hi: i64) -> Expr {
    (lo..hi)
        .map(|k| Expr::Bin {
            op: BinOp::Or,
            lhs: Box::new(Expr::Bin {
                op: BinOp::Ne,
                lhs: Box::new(Expr::Var(var.to_string())),
                rhs: Box::new(Expr::Int(k)),
            }),
            rhs: Box::new(substitute_var(e, var, &Expr::Int(k))),
        })
        .reduce(|acc, case| Expr::Bin {
            op: BinOp::And,
            lhs: Box::new(acc),
            rhs: Box::new(case),
        })
        .expect("bounded range is non-empty")
}

/// The variable that stands for the length of the parameter `name`. The `#` cannot
/// appear in a source identifier, so it never clashes with a user variable.
fn len_symbol(name: &str) -> String {
    format!("{name}#len")
}

/// The fact `len(name) <op> value`, as an expression over [`len_symbol`].
fn len_fact(name: &str, op: BinOp, value: i64) -> Expr {
    Expr::Bin {
        op,
        lhs: Box::new(Expr::Var(len_symbol(name))),
        rhs: Box::new(Expr::Int(value)),
    }
}

/// The dotted path of a variable or field expression, e.g. `buf.data`.
fn expr_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Var(v) => Some(v.clone()),
        Expr::Field { base, field } => Some(format!("{base}.{field}")),
        Expr::Old(inner) => expr_path(inner),
        _ => None,
    }
}

/// Rewrite every `path.len()` in `expr` to an integer literal (see [`resolve_array_lengths`]).
fn resolve_len_expr(expr: &Expr, lengths: &HashMap<String, Expr>) -> Result<Expr, String> {
    let go = |e: &Expr| resolve_len_expr(e, lengths);
    // The length of the array at `path`, or an error naming the unresolved `path.len()`.
    let length_of = |path: &str| -> Result<Expr, String> {
        match lengths.get(path) {
            Some(n) => Ok(n.clone()),
            None => Err(format!(
                "`{path}.len()` is not statically known: only array parameters `[T; N]` or \
                 `[T]`, and fixed-size array struct fields, have a length in contracts"
            )),
        }
    };
    Ok(match expr {
        // `x.len()` on a single identifier parses as a method call.
        Expr::MethodCall(m) if m.method == "len" && m.args.is_empty() => {
            length_of(&expr_path(&m.receiver).unwrap_or_default())?
        }
        // `x.f.len()` parses as a call to the dotted name `x.f.len`.
        Expr::Call(c) if c.args.is_empty() && c.func.ends_with(".len") => {
            length_of(&c.func[..c.func.len() - ".len".len()])?
        }
        Expr::Unary { op, expr } => Expr::Unary {
            op: *op,
            expr: Box::new(go(expr)?),
        },
        Expr::Bin { op, lhs, rhs } => Expr::Bin {
            op: *op,
            lhs: Box::new(go(lhs)?),
            rhs: Box::new(go(rhs)?),
        },
        Expr::Old(e) => Expr::Old(Box::new(go(e)?)),
        Expr::Index(i) => Expr::Index(IndexExpr {
            receiver: Box::new(go(&i.receiver)?),
            index: Box::new(go(&i.index)?),
        }),
        Expr::Call(c) => Expr::Call(CallExpr {
            func: c.func.clone(),
            args: c.args.iter().map(go).collect::<Result<_, _>>()?,
        }),
        Expr::MethodCall(m) => Expr::MethodCall(MethodCallExpr {
            receiver: Box::new(go(&m.receiver)?),
            method: m.method.clone(),
            args: m.args.iter().map(go).collect::<Result<_, _>>()?,
        }),
        Expr::Aggregate(a) => Expr::Aggregate(AggregateExpr {
            op: a.op,
            args: a.args.iter().map(go).collect::<Result<_, _>>()?,
        }),
        Expr::Forall(f) => Expr::Forall(ForallExpr {
            var: f.var.clone(),
            var_ty: f.var_ty.clone(),
            domain: match &f.domain {
                Some(d) => Some(Box::new(go(d)?)),
                None => None,
            },
            body: Box::new(go(&f.body)?),
        }),
        Expr::If(i) => Expr::If(IfExpr {
            condition: Box::new(go(&i.condition)?),
            then_expr: Box::new(go(&i.then_expr)?),
            else_expr: Box::new(go(&i.else_expr)?),
        }),
        Expr::Match(m) => Expr::Match(MatchExpr {
            scrutinee: Box::new(go(&m.scrutinee)?),
            arms: m
                .arms
                .iter()
                .map(|a| {
                    Ok(ExprMatchArm {
                        pattern: a.pattern.clone(),
                        expr: go(&a.expr)?,
                    })
                })
                .collect::<Result<_, String>>()?,
        }),
        Expr::Range { lo, hi } => Expr::Range {
            lo: Box::new(go(lo)?),
            hi: Box::new(go(hi)?),
        },
        Expr::Try(e) => Expr::Try(Box::new(go(e)?)),
        other => other.clone(),
    })
}

pub fn extract(modules: &[Module]) -> Result<Vec<VerificationProblem>, String> {
    let modules = &expand_symbolic_indices(&resolve_array_lengths(modules)?);
    let mut invariants: HashMap<String, &Invariant> = HashMap::new();
    // Fields declared by each invariant-bearing type, derived from the bare
    // variable names used in the invariant's constraints (e.g. `Wallet {
    // balance >= 0 }` => field `balance`).
    let mut invariant_fields: HashMap<String, HashSet<String>> = HashMap::new();
    // Declared resource class per type name, from `@resource(class = "...")`
    // on an `invariant` or `struct` item -- the only two item kinds it's
    // accepted on. Used below to attribute a touched field back to a
    // resource class via the field's base variable's declared type.
    let mut resource_classes: HashMap<String, String> = HashMap::new();
    for m in modules {
        for item in &m.items {
            match item {
                Item::Invariant(inv) => {
                    invariants.insert(inv.name.clone(), inv);
                    let entry = invariant_fields.entry(inv.name.clone()).or_default();
                    for c in &inv.constraints {
                        collect_vars(c, entry);
                    }
                    if let Some(class) = inv.resource_class() {
                        resource_classes.insert(inv.name.clone(), class.to_string());
                    }
                }
                Item::Struct(s) => {
                    if let Some(class) = s.resource_class() {
                        resource_classes.insert(s.name.clone(), class.to_string());
                    }
                }
                _ => {}
            }
        }
    }

    // Build a map of function names to their specs for modular verification.
    let mut func_specs: HashMap<String, &Func> = HashMap::new();
    for m in modules {
        for item in &m.items {
            if let Item::Func(f) = item {
                func_specs.insert(f.name.clone(), f);
            }
        }
    }

    let mut problems = Vec::new();
    for m in modules {
        for item in &m.items {
            if let Item::Func(f) = item {
                problems.extend(build_problems(
                    f,
                    &invariants,
                    &invariant_fields,
                    &resource_classes,
                    &func_specs,
                )?);
            }
        }
    }
    Ok(problems)
}

/// Scan an expression for `Call` nodes and add the callee's ensures as
/// premises. Uses `visited_calls` to avoid infinite recursion on recursive
/// contract references.
fn collect_call_ensures(
    expr: &Expr,
    func_specs: &HashMap<String, &Func>,
    premises: &mut Vec<Constraint>,
    visited: &mut HashSet<String>,
    field_fn: &Naming,
    var_fn: &dyn Fn(&str) -> String,
) -> Result<(), String> {
    match expr {
        Expr::Call(c) => {
            if let Some(callee) = func_specs.get(&c.func) {
                if !visited.contains(&c.func) {
                    visited.insert(callee.name.clone());
                    // Substitute callee parameters with actual arguments.
                    for ensures in &callee.ensures {
                        let mut substituted = ensures.clone();
                        for (param, arg) in callee.params.iter().zip(&c.args) {
                            substituted = substitute_var(&substituted, &param.name, arg);
                            // A slice parameter's length symbol must follow the argument.
                            // Only a parameter name can be mapped; any other argument
                            // would leave the callee's symbol free, and it could alias a
                            // caller variable of the same name.
                            if matches!(param.ty, Type::Slice(_)) {
                                let sym = len_symbol(&param.name);
                                let mut mentioned = HashSet::new();
                                collect_vars(&substituted, &mut mentioned);
                                if mentioned.contains(&sym) {
                                    let Expr::Var(arg_name) = arg else {
                                        return Err(format!(
                                            "the length of `{}` passed to `{}` is not \
                                             statically known: pass a parameter to a slice \
                                             parameter whose length a contract uses",
                                            pretty(arg),
                                            c.func
                                        ));
                                    };
                                    substituted = substitute_var(
                                        &substituted,
                                        &sym,
                                        &Expr::Var(len_symbol(arg_name)),
                                    );
                                }
                            }
                        }
                        // Convert to constraints and add as premises.
                        let constraints = to_constraints(&substituted, field_fn, var_fn)?;
                        premises.extend(constraints);
                    }
                }
                // Recurse into arguments.
                for a in &c.args {
                    collect_call_ensures(a, func_specs, premises, visited, field_fn, var_fn)?;
                }
            }
        }
        Expr::MethodCall(m) => {
            collect_call_ensures(&m.receiver, func_specs, premises, visited, field_fn, var_fn)?;
            for a in &m.args {
                collect_call_ensures(a, func_specs, premises, visited, field_fn, var_fn)?;
            }
        }
        Expr::Bin { lhs, rhs, .. } => {
            collect_call_ensures(lhs, func_specs, premises, visited, field_fn, var_fn)?;
            collect_call_ensures(rhs, func_specs, premises, visited, field_fn, var_fn)?;
        }
        Expr::Unary { expr, .. } => {
            collect_call_ensures(expr, func_specs, premises, visited, field_fn, var_fn)?;
        }
        Expr::Old(e) => {
            collect_call_ensures(e, func_specs, premises, visited, field_fn, var_fn)?;
        }
        Expr::If(i) => {
            collect_call_ensures(
                &i.condition,
                func_specs,
                premises,
                visited,
                field_fn,
                var_fn,
            )?;
            collect_call_ensures(
                &i.then_expr,
                func_specs,
                premises,
                visited,
                field_fn,
                var_fn,
            )?;
            collect_call_ensures(
                &i.else_expr,
                func_specs,
                premises,
                visited,
                field_fn,
                var_fn,
            )?;
        }
        Expr::Forall(f) => {
            collect_call_ensures(&f.body, func_specs, premises, visited, field_fn, var_fn)?;
        }
        _ => {}
    }
    Ok(())
}

/// Collect bare variable names referenced in an expression (used to discover an
/// invariant-bearing type's fields).
fn collect_vars(expr: &Expr, out: &mut HashSet<String>) {
    match expr {
        Expr::Var(v) => {
            out.insert(v.clone());
        }
        Expr::Old(e) => collect_vars(e, out),
        Expr::Unary { expr, .. } => collect_vars(expr, out),
        Expr::Bin { lhs, rhs, .. } => {
            collect_vars(lhs, out);
            collect_vars(rhs, out);
        }
        Expr::Index(i) => {
            collect_vars(&i.receiver, out);
            collect_vars(&i.index, out);
        }
        Expr::Call(c) => {
            for a in &c.args {
                collect_vars(a, out);
            }
        }
        Expr::MethodCall(m) => {
            collect_vars(&m.receiver, out);
            for a in &m.args {
                collect_vars(a, out);
            }
        }
        Expr::If(i) => {
            collect_vars(&i.condition, out);
            collect_vars(&i.then_expr, out);
            collect_vars(&i.else_expr, out);
        }
        Expr::Match(m) => {
            collect_vars(&m.scrutinee, out);
            for a in &m.arms {
                collect_vars(&a.expr, out);
            }
        }
        _ => {}
    }
}

fn build_problems(
    func: &Func,
    invariants: &HashMap<String, &Invariant>,
    invariant_fields: &HashMap<String, HashSet<String>>,
    resource_classes: &HashMap<String, String>,
    func_specs: &HashMap<String, &Func>,
) -> Result<Vec<VerificationProblem>, String> {
    let var_fn = |name: &str| name.to_string();
    let pre_fn = |b: &str, f: &str| pre_field(b, f);
    let post_fn = |b: &str, f: &str| post_field(b, f);

    // Collect requires clauses as DNF branches.
    // Each requires expression produces one or more branches; we combine them
    // via Cartesian product so `requires a || b` and `requires c` yields two
    // branches: {a, c} and {b, c}.
    let mut premise_dnf: Vec<Vec<Constraint>> = vec![vec![]];
    for r in &func.requires {
        let branches = to_constraints_dnf(&expand_ne_premise(r), &pre_fn, &var_fn)?;
        premise_dnf = combine_dnf(&premise_dnf, &branches);
    }

    // Modular verification: for each call in requires/ensures, add the
    // callee's ensures as additional premises. This allows the verifier to
    // use the callee's postconditions when checking the caller's contracts.
    let mut call_ensures_premises: Vec<Constraint> = Vec::new();
    let mut visited_calls: HashSet<String> = HashSet::new();
    for r in &func.requires {
        collect_call_ensures(
            r,
            func_specs,
            &mut call_ensures_premises,
            &mut visited_calls,
            &pre_fn,
            &var_fn,
        )?;
    }
    for e in &func.ensures {
        collect_call_ensures(
            e,
            func_specs,
            &mut call_ensures_premises,
            &mut visited_calls,
            &pre_fn,
            &var_fn,
        )?;
    }
    for branch in &mut premise_dnf {
        branch.extend(call_ensures_premises.iter().cloned());
    }

    // type constraints (e.g. PositiveInt => x >= 1) — these are always
    // conjunctions (no disjunction), so they extend every branch.
    let mut type_constraints: Vec<Constraint> = Vec::new();
    for p in &func.params {
        if p.ty.name().starts_with("Positive") {
            let ge = Linear::var(&p.name).sub(&Linear::constant_only(1));
            type_constraints.push(Constraint(ge, Relation::Ge));
        }
    }

    // entry invariants for parameters whose type has an invariant
    let mut inv_constraints: Vec<Constraint> = Vec::new();
    for p in &func.params {
        if let Some(inv) = invariants.get(p.ty.name()) {
            for c in &inv.constraints {
                let inst = instantiate(c, &p.name);
                inv_constraints.extend(to_constraints(&inst, &pre_fn, &var_fn)?);
            }
        }
    }

    // Append type constraints and invariant constraints to every branch.
    for branch in &mut premise_dnf {
        branch.extend(type_constraints.iter().cloned());
        branch.extend(inv_constraints.iter().cloned());
    }

    // mutate state assignments -> equality premises defining post vars.
    // A top-level `if`/`else` in a function body splits into two branches
    // (guarded by the condition and its negation), each carrying its own
    // mutation constraints and set of assigned fields, so a conditional
    // mutation like `if flag == 1 { c.v += 1 } else { c.v = 0 }` produces two
    // separate verification branches instead of being silently ignored.
    let mut referenced: HashSet<(String, String)> = HashSet::new();
    for r in &func.requires {
        collect_fields(r, &mut referenced);
    }
    for e in &func.ensures {
        collect_fields(e, &mut referenced);
    }
    collect_body_referenced_fields(&func.body, &mut referenced);
    for p in &func.params {
        if let Some(fields) = invariant_fields.get(p.ty.name()) {
            for f in fields {
                referenced.insert((p.name.clone(), f.clone()));
            }
        }
    }

    let body_branches = process_body_stmts(
        &func.body,
        vec![BodyBranch {
            extra_premises: Vec::new(),
            mutations: Vec::new(),
            assigned: HashSet::new(),
        }],
        &pre_fn,
        &var_fn,
    )?;

    // Resource-class provenance (tpt-writ's Phase 4): a derived static fact,
    // not a proof obligation -- there is nothing here for the verifier to
    // entail. Which declared resource classes (from `@resource(class = "...")`
    // on the base variable's type) does this function's body touch, and what
    // is the coarsest mode observed against each? A field written in *any*
    // branch counts as `Write` for the whole function, and a field on a type
    // with no `@resource` tag contributes no entry at all -- same fail-closed
    // spirit as the rest of this pipeline: report the coarser fact when in
    // doubt, and stay silent (rather than guess `Read`) when untracked.
    let mut written: HashSet<(String, String)> = HashSet::new();
    for b in &body_branches {
        written.extend(b.assigned.iter().cloned());
    }
    let mut resource_accesses: BTreeMap<String, AccessMode> = BTreeMap::new();
    for (base, field) in &referenced {
        let Some(param) = func.params.iter().find(|p| &p.name == base) else {
            continue;
        };
        let Some(class) = resource_classes.get(param.ty.name()) else {
            continue;
        };
        let mode = if written.contains(&(base.clone(), field.clone())) {
            AccessMode::Write
        } else {
            AccessMode::Read
        };
        resource_accesses
            .entry(class.clone())
            .and_modify(|m| *m = (*m).max(mode))
            .or_insert(mode);
    }

    // Cartesian product: every premise branch paired with every body branch.
    // Each combined branch gets that body branch's extra (if-condition)
    // premises, its mutation constraints, and frame axioms computed from its
    // own assigned-field set (fields referenced but not assigned in *this*
    // branch keep their pre-state value).
    let mut combined_dnf: Vec<Vec<Constraint>> = Vec::new();
    for premise_branch in &premise_dnf {
        for body_branch in &body_branches {
            let mut branch = premise_branch.clone();
            branch.extend(body_branch.extra_premises.iter().cloned());
            branch.extend(body_branch.mutations.iter().cloned());
            for (base, field) in &referenced {
                if !body_branch
                    .assigned
                    .contains(&(base.clone(), field.clone()))
                {
                    let post = Linear::var(&post_field(base, field));
                    let pre = Linear::var(&pre_field(base, field));
                    branch.push(Constraint(post.sub(&pre), Relation::Eq));
                }
            }
            combined_dnf.push(branch);
        }
    }
    let premise_dnf = combined_dnf;

    // Build one VerificationProblem per DNF branch.
    let mut problems = Vec::new();
    // Symbolic-index cases for the ensures: each problem assumes one value per index variable and
    // states the ensures at that value (see `ensures_index_cases`).
    let index_cases = ensures_index_cases(func);
    let case_ensures: Vec<Vec<Expr>> = index_cases
        .iter()
        .map(|case| {
            func.ensures
                .iter()
                .map(|e| {
                    case.iter().fold(e.clone(), |acc, (var, k)| {
                        substitute_var(&acc, var, &Expr::Int(*k))
                    })
                })
                .collect()
        })
        .collect();
    for (idx, base_premises) in premise_dnf.iter().enumerate() {
        for (case, ensures) in index_cases.iter().zip(&case_ensures) {
            let mut premises: Vec<Constraint> = base_premises.clone();
            for (var, k) in case {
                premises.push(Constraint(
                    Linear::var(var).sub(&Linear::constant_only(*k)),
                    Relation::Eq,
                ));
            }
            let premise_bounds = collect_var_bounds(&premises);

            // conclusions: ensures + exit invariants
            let mut conclusions: Vec<Conclusion> = Vec::new();
            let mut next_or_group: usize = 0;
            for (i, e) in ensures.iter().enumerate() {
                let mut approximated = false;
                let dnf = to_constraints_bounded_dnf(
                    e,
                    &post_fn,
                    &var_fn,
                    &premise_bounds,
                    &mut approximated,
                )?;
                let location = func.ensures_spans.get(i).copied().unwrap_or(func.span);
                if dnf.len() == 1 {
                    // Single branch (conjunction) — one conclusion.
                    for c in &dnf[0] {
                        conclusions.push(Conclusion {
                            description: format!("ensures: {}", pretty(e)),
                            constraint: c.clone(),
                            is_ensures: true,
                            is_approximation: approximated,
                            location,
                            or_group: None,
                            or_branch: None,
                        });
                    }
                } else {
                    // Disjunction: each branch is an alternative. At least one
                    // branch must be entailed. We track them with a shared
                    // `or_group` id so the verifier knows they form a disjunction.
                    let group_id = next_or_group;
                    next_or_group += 1;
                    for (branch_idx, branch) in dnf.iter().enumerate() {
                        for c in branch {
                            conclusions.push(Conclusion {
                                description: format!(
                                    "ensures: {} [branch {}]",
                                    pretty(e),
                                    branch_idx
                                ),
                                constraint: c.clone(),
                                is_ensures: true,
                                is_approximation: approximated,
                                location,
                                or_group: Some(group_id),
                                or_branch: Some(branch_idx),
                            });
                        }
                    }
                }
            }
            for p in &func.params {
                if let Some(inv) = invariants.get(p.ty.name()) {
                    for (j, c) in inv.constraints.iter().enumerate() {
                        let inst = instantiate(c, &p.name);
                        let mut approximated = false;
                        let cs = to_constraints_bounded(
                            &inst,
                            &post_fn,
                            &var_fn,
                            &premise_bounds,
                            &mut approximated,
                        )?;
                        let location = inv.constraint_spans.get(j).copied().unwrap_or(inv.span);
                        for c2 in cs {
                            conclusions.push(Conclusion {
                                description: format!(
                                    "invariant {} maintained: {}",
                                    inv.name,
                                    pretty(&inst)
                                ),
                                constraint: c2,
                                is_ensures: false,
                                is_approximation: approximated,
                                location,
                                or_group: None,
                                or_branch: None,
                            });
                        }
                    }
                }
            }

            let func_name = if premise_dnf.len() == 1 {
                func.name.clone()
            } else {
                format!("{}[branch {}]", func.name, idx)
            };

            // Obligations: each constant index into a slice parameter must be in bounds. Found on
            // the lowered constraints, so indices produced by `forall` unrolling or call
            // substitution are covered too.
            let slices: HashSet<String> = func
                .params
                .iter()
                .filter(|p| matches!(p.ty, Type::Slice(_)))
                .map(|p| p.name.clone())
                .collect();
            let obligations = slice_index_obligations(
                premises
                    .iter()
                    .chain(conclusions.iter().map(|c| &c.constraint)),
                &slices,
                func.span,
            );
            conclusions.extend(obligations);

            problems.push(VerificationProblem {
                func_name,
                func_span: func.span,
                premises: premises.clone(),
                conclusions,
                resource_accesses: resource_accesses.clone(),
            });
        }
    }

    Ok(problems)
}

#[cfg(test)]
mod slice_call_tests {
    //! Call-site handling of slice lengths (Phase 20). `collect_call_ensures` is tested
    //! directly, because contract-level calls do not yet lower to linear arithmetic, so
    //! no end-to-end verification reaches this path.
    use super::*;

    /// The call premises that the `caller` function's first `requires` clause produces.
    fn call_premises(src: &str) -> Result<Vec<Constraint>, String> {
        let modules = tpt_telos_parser::parse(src).expect("parse");
        let resolved = resolve_array_lengths(&modules)?;
        let mut func_specs: HashMap<String, &Func> = HashMap::new();
        for item in resolved.iter().flat_map(|m| m.items.iter()) {
            if let Item::Func(f) = item {
                func_specs.insert(f.name.clone(), f);
            }
        }
        let caller = *func_specs.get("caller").expect("caller in source");
        let pre_fn = |b: &str, f: &str| pre_field(b, f);
        let var_fn = |n: &str| n.to_string();
        let mut premises = Vec::new();
        let mut visited = HashSet::new();
        collect_call_ensures(
            &caller.requires[0],
            &func_specs,
            &mut premises,
            &mut visited,
            &pre_fn,
            &var_fn,
        )?;
        Ok(premises)
    }

    fn mentions(premises: &[Constraint], name: &str) -> bool {
        premises
            .iter()
            .any(|Constraint(lin, _)| lin.terms.iter().any(|(v, _)| v == name))
    }

    const SIZED: &str = r#"
module M {
    func sized(a: [Int]) -> Int
        ensures a.len() == 3
    {
    }
"#;

    #[test]
    fn parameter_argument_hands_its_length_symbol_to_the_callee_fact() {
        let src = format!(
            "{SIZED}
    func caller(xs: [Int]) -> Int
        requires sized(xs) >= 0
    {{
    }}
}}
"
        );
        let premises = call_premises(&src).expect("premises");
        assert!(
            mentions(&premises, "xs#len"),
            "xs#len should be in the premise"
        );
        assert!(
            !mentions(&premises, "a#len"),
            "callee symbol must be substituted"
        );
    }

    #[test]
    fn field_argument_to_a_length_using_slice_is_rejected() {
        // `b.items` has no symbol to hand over, so its length cannot be tracked.
        let src = format!(
            "{SIZED}
    struct Bag {{
        items: [Int; 2]
    }}
    func caller(b: Bag) -> Int
        requires sized(b.items) >= 0
    {{
    }}
}}
"
        );
        let err = call_premises(&src).expect_err("field argument should be rejected");
        assert!(
            err.contains("not statically known"),
            "unexpected error: {err}"
        );
    }
}
