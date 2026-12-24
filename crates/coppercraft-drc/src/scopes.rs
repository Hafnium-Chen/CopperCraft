//! Rule scopes DRC cannot evaluate.

use super::*;
use coppercraft_model::rules::Expr;

impl Ctx<'_> {
    /// One warning for each enabled rule whose scope uses something that cannot be evaluated: an
    /// Altium function or property CopperCraft does not have, or a scope that does not parse.
    /// That part counts as false, so the rule may match nothing, and `not` of it everything.
    pub(crate) fn unsupported_scopes(&mut self) {
        for rule in self.rules.iter().filter(|r| used(r)) {
            let (a, b) = rule.queries();
            let mut odd = vec![];
            for q in [a, b] {
                q.expr.each(&mut |e| odd.extend(unsupported(e)));
            }
            odd.sort();
            odd.dedup();
            if odd.is_empty() {
                continue;
            }
            let message = format!(
                "{}: the scope uses {}, which CopperCraft cannot evaluate, so that part counts as false and the rule may match nothing, or with `not` everything; rewrite the scope with nets, net classes, parts, layers or object kinds (rules.set {{\"name\": \"{}\", \"scope1\": \"InNet('GND') or InComponent('U1')\"}})",
                label(rule, ""), odd.join(", "), rule.name()
            );
            self.out.push(Violation { kind: Kind::UncheckedScope, message, at: pt(0, 0), items: vec![] });
        }
    }
}

/// Whether the rule's scope matters: DRC checks the rule, or the Gerbers apply it to the mask or paste.
pub(crate) fn used(r: &Rule) -> bool {
    r.enabled() && (checks(&r.kind()) || matches!(r.kind(), RuleKind::SolderMaskExpansion | RuleKind::PasteMaskExpansion))
}

/// What `e` itself asks that DRC cannot answer.
fn unsupported(e: &Expr) -> Option<String> {
    if Info::answers(e) {
        return None;
    }
    match e {
        Expr::Unsupported(name) | Expr::Cmp(name, ..) => Some(name.clone()),
        Expr::Call(f, _) => Some(format!("{f:?}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn warnings(rules: Vec<Rule>) -> Vec<String> {
        let b = Board { rules, ..Default::default() };
        check(&b).into_iter().filter(|v| v.kind == Kind::UncheckedScope).map(|v| v.message).collect()
    }

    fn rule(name: &str, scope1: &str, scope2: &str) -> Rule {
        let mut r = Rule::new(RuleKind::Clearance, name, 1);
        r.set_scope1(scope1);
        r.set_scope2(scope2);
        r
    }

    #[test]
    fn a_scope_drc_cannot_evaluate_is_reported_once_for_each_enabled_rule() {
        // An unknown function, alone, negated and on both sides: one warning for the rule.
        for (scope1, scope2, what) in [
            ("InNet('A') and IsBGA", "All", "IsBGA"),
            ("not IsBGA", "IsLCC or IsBGA", "IsBGA, IsLCC"),
            ("InPadClass('Thermal')", "All", "InPadClass"),
            ("All", "InRoom('Radio')", "InRoom"),
            ("InDifferentialPairClass('USB')", "All", "InDifferentialPairClass"),
            ("Colour = 'red'", "All", "Colour"),
            ("PadClass = 'Thermal'", "All", "PadClass"),
            ("TrackWidth > 10mil", "All", "TrackWidth"),
            ("InNet('A'", "All", "InNet('A'"),
        ] {
            let w = warnings(vec![rule("Odd", scope1, scope2)]);
            assert_eq!(w.len(), 1, "{scope1} / {scope2}: {w:?}");
            assert!(w[0].starts_with(&format!("Clearance (Odd): the scope uses {what}, which CopperCraft cannot evaluate")), "{}", w[0]);
            assert!(w[0].contains("rules.set {\"name\": \"Odd\", \"scope1\": "), "{}", w[0]);
        }
        // Scopes it can evaluate, and a disabled rule, say nothing.
        for scope in ["All", "", "InNet('A') or InNetClass('P')", "HoleDiameter > 10mil", "Net Like 'A*' and OnLayer('Top Layer')", "IsVia and not InComponent('U1')", "InAnyDifferentialPair and OnMid", "inPoly or IsThruPin or iswire", "IsKeepOut", "InPadClass('All Pads')"] {
            assert!(warnings(vec![rule("Fine", scope, "All")]).is_empty(), "{scope}");
        }
        let mut off = rule("Off", "IsBGA", "All");
        off.set_enabled(false);
        assert!(warnings(vec![off]).is_empty());
        let mut pair = Rule::new(RuleKind::DiffPairsRouting, "Pairs", 1);
        pair.set_scope1("InDifferentialPair('USB')");
        assert!(warnings(vec![pair]).is_empty());
        // Mask and paste expansion rules are applied when Gerbers are made: theirs count too.
        let mut mask = Rule::new(RuleKind::SolderMaskExpansion, "Mask", 1);
        mask.set_scope1("IsBGA");
        assert_eq!(warnings(vec![mask.clone()]).len(), 1);
        // So does a component class the board does not have.
        mask.set_scope1("InComponentClass('Fine')");
        let w = warnings(vec![mask]);
        assert!(w.len() == 1 && w[0].contains("component class Fine, which the board does not have"), "{w:?}");
    }
}
