//! Rule kinds, their Altium `RULEKIND` names and categories.

/// Altium's rule categories (the folders in the PCB Rules and Constraints Editor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Electrical,
    Routing,
    Smt,
    Mask,
    Plane,
    Testpoint,
    Manufacturing,
    HighSpeed,
    Placement,
    SignalIntegrity,
    Other,
}

macro_rules! kinds {
    ($($v:ident = $name:literal, $cat:ident, $binary:literal, $code:expr, $doc:literal;)*) => {
        /// A PCB rule kind. `Other` keeps a `RULEKIND` this crate does not know.
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum RuleKind {
            $(#[doc = $doc] $v,)*
            /// A signal integrity rule (typed by name only; its values stay opaque).
            SignalIntegrity(SiKind),
            Other(String),
        }

        impl RuleKind {
            /// Every known non signal integrity kind, in Altium's editor order.
            pub const ALL: &'static [RuleKind] = &[$(RuleKind::$v,)*];

            /// The `RULEKIND` string.
            pub fn name(&self) -> &str {
                match self {
                    $(RuleKind::$v => $name,)*
                    RuleKind::SignalIntegrity(s) => s.name(),
                    RuleKind::Other(s) => s,
                }
            }

            pub fn category(&self) -> Category {
                match self {
                    $(RuleKind::$v => Category::$cat,)*
                    RuleKind::SignalIntegrity(_) => Category::SignalIntegrity,
                    RuleKind::Other(_) => Category::Other,
                }
            }

            /// True for rules with two scopes (Where The First Object Matches / Second).
            pub fn is_binary(&self) -> bool {
                match self {
                    $(RuleKind::$v => $binary,)*
                    RuleKind::SignalIntegrity(_) | RuleKind::Other(_) => false,
                }
            }

            /// The `u16` that precedes a record in a PcbDoc `Rules6` stream, where known.
            pub fn rules6_code(&self) -> Option<u16> {
                match self {
                    $(RuleKind::$v => $code,)*
                    RuleKind::SignalIntegrity(_) | RuleKind::Other(_) => None,
                }
            }

            /// Parse a `RULEKIND` string (case-insensitive; a few legacy aliases accepted).
            pub fn parse(s: &str) -> RuleKind {
                let t = s.trim();
                $(if t.eq_ignore_ascii_case($name) { return RuleKind::$v; })*
                match t.to_ascii_lowercase().as_str() {
                    "modifiedpolygon" => return RuleKind::ModifiedPolygon,
                    "creepagedistance" => return RuleKind::Creepage,
                    "powerplaneconnectstyle" => return RuleKind::PlaneConnect,
                    "powerplaneclearance" => return RuleKind::PlaneClearance,
                    "polygonconnectstyle" => return RuleKind::PolygonConnect,
                    _ => {}
                }
                if let Some(si) = SiKind::parse(t) {
                    return RuleKind::SignalIntegrity(si);
                }
                RuleKind::Other(t.to_string())
            }
        }
    };
}

// Rules6 codes marked Some were verified against real PcbDoc files; None means unknown.
kinds! {
    // Electrical
    Clearance = "Clearance", Electrical, true, Some(0), "Electrical clearance between copper objects.";
    ShortCircuit = "ShortCircuit", Electrical, true, Some(15), "Whether different nets may touch.";
    UnRoutedNet = "UnRoutedNet", Electrical, false, Some(16), "Connections not yet routed.";
    UnConnectedPin = "UnConnectedPin", Electrical, false, None, "Pins with no connection.";
    ModifiedPolygon = "UnpouredPolygon", Electrical, false, Some(62), "Modified Polygon (RULEKIND UnpouredPolygon).";
    Creepage = "Creepage", Electrical, true, None, "Creepage distance (surface path) between objects.";
    // Routing
    Width = "Width", Routing, false, Some(2), "Track width.";
    RoutingTopology = "RoutingTopology", Routing, false, Some(7), "Net topology.";
    RoutingPriority = "RoutingPriority", Routing, false, Some(8), "Autorouter priority.";
    RoutingLayers = "RoutingLayers", Routing, false, Some(9), "Layers routing may use.";
    RoutingCorners = "RoutingCorners", Routing, false, Some(10), "Corner style and setback.";
    RoutingVias = "RoutingVias", Routing, false, Some(11), "Via diameter and hole.";
    FanoutControl = "FanoutControl", Routing, false, Some(49), "SMD fanout options.";
    DiffPairsRouting = "DiffPairsRouting", Routing, false, Some(51), "Differential pair width and gap.";
    // SMT
    SmdToCorner = "SMDToCorner", Smt, false, None, "Distance from SMD pad to first track corner.";
    SmdToPlane = "SMDToPlane", Smt, false, None, "Distance from SMD pad to plane connection.";
    SmdNeckDown = "SMDNeckDown", Smt, false, Some(47), "Track neck-down at SMD pads.";
    SmdEntry = "SMDEntry", Smt, false, None, "Allowed SMD pad entry sides.";
    // Mask
    SolderMaskExpansion = "SolderMaskExpansion", Mask, false, Some(13), "Solder mask opening expansion.";
    PasteMaskExpansion = "PasteMaskExpansion", Mask, false, Some(14), "Paste mask expansion.";
    // Plane
    PlaneConnect = "PlaneConnect", Plane, false, Some(6), "Power plane connect style.";
    PlaneClearance = "PlaneClearance", Plane, false, Some(12), "Power plane clearance.";
    PolygonConnect = "PolygonConnect", Plane, false, Some(20), "Polygon connect style.";
    // Testpoint
    FabricationTestpoint = "FabricationTestpoint", Testpoint, false, Some(43), "Fabrication testpoint style.";
    FabricationTestPointUsage = "FabricationTestPointUsage", Testpoint, false, Some(44), "Fabrication testpoint usage.";
    AssemblyTestpoint = "AssemblyTestpoint", Testpoint, false, Some(57), "Assembly testpoint style.";
    AssemblyTestPointUsage = "AssemblyTestPointUsage", Testpoint, false, Some(58), "Assembly testpoint usage.";
    // Manufacturing
    MinimumAnnularRing = "MinimumAnnularRing", Manufacturing, false, Some(19), "Minimum annular ring.";
    AcuteAngle = "AcuteAngle", Manufacturing, false, Some(21), "Minimum track angle.";
    HoleSize = "HoleSize", Manufacturing, false, Some(42), "Hole size limits.";
    LayerPairs = "LayerPairs", Manufacturing, false, Some(48), "Enforce drill layer pairs.";
    HoleToHoleClearance = "HoleToHoleClearance", Manufacturing, true, Some(52), "Hole to hole clearance.";
    MinimumSolderMaskSliver = "MinimumSolderMaskSliver", Manufacturing, true, Some(53), "Minimum solder mask sliver.";
    SilkToSolderMaskClearance = "SilkToSolderMaskClearance", Manufacturing, true, Some(54), "Silk to solder mask clearance.";
    SilkToSilkClearance = "SilkToSilkClearance", Manufacturing, true, Some(55), "Silk to silk clearance.";
    NetAntennae = "NetAntennae", Manufacturing, false, Some(56), "Net antennae tolerance.";
    SilkToBoardRegionClearance = "SilkToBoardRegionClearance", Manufacturing, false, Some(59), "Silk to board region clearance.";
    BoardOutlineClearance = "BoardOutlineClearance", Manufacturing, false, Some(63), "Board outline clearance.";
    // High speed
    ParallelSegment = "ParallelSegment", HighSpeed, true, None, "Parallel segment limits.";
    Length = "Length", HighSpeed, false, Some(3), "Net length limits.";
    MatchedLengths = "MatchedLengths", HighSpeed, false, Some(4), "Matched net lengths.";
    DaisyChainStubLength = "DaisyChainStubLength", HighSpeed, false, None, "Daisy chain stub length.";
    ViasUnderSmd = "ViasUnderSMD", HighSpeed, false, Some(17), "Vias under SMD pads.";
    MaximumViaCount = "MaximumViaCount", HighSpeed, false, None, "Maximum via count.";
    MaxViaStubLength = "MaxViaStubLength", HighSpeed, false, None, "Maximum via stub length (back drilling).";
    ReturnPath = "ReturnPath", HighSpeed, false, None, "Return path reference plane.";
    // Placement
    RoomDefinition = "RoomDefinition", Placement, false, Some(22), "Room definition.";
    ComponentClearance = "ComponentClearance", Placement, true, Some(24), "Component to component clearance.";
    ComponentOrientations = "ComponentOrientations", Placement, false, None, "Permitted component orientations.";
    PermittedLayers = "PermittedLayers", Placement, false, None, "Permitted placement layers.";
    NetsToIgnore = "NetsToIgnore", Placement, false, None, "Nets ignored during placement.";
    Height = "Height", Placement, false, Some(50), "Component height.";
}

macro_rules! si_kinds {
    ($($v:ident = $name:literal;)*) => {
        /// Signal integrity rule kinds. Values are kept as raw properties.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum SiKind { $($v,)* }

        impl SiKind {
            pub const ALL: &'static [SiKind] = &[$(SiKind::$v,)*];

            pub fn name(self) -> &'static str {
                match self { $(SiKind::$v => $name,)* }
            }

            pub fn parse(s: &str) -> Option<SiKind> {
                $(if s.eq_ignore_ascii_case($name) { return Some(SiKind::$v); })*
                None
            }
        }
    };
}

si_kinds! {
    SignalStimulus = "SignalStimulus";
    OvershootFalling = "OvershootFalling";
    OvershootRising = "OvershootRising";
    UndershootFalling = "UndershootFalling";
    UndershootRising = "UndershootRising";
    MaxMinImpedance = "MaxMinImpedance";
    SignalTopValue = "SignalTopValue";
    SignalBaseValue = "SignalBaseValue";
    FlightTimeRising = "FlightTimeRising";
    FlightTimeFalling = "FlightTimeFalling";
    SlopeRising = "SlopeRising";
    SlopeFalling = "SlopeFalling";
    SupplyNets = "SupplyNets";
}

impl std::fmt::Display for RuleKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for k in RuleKind::ALL {
            assert_eq!(&RuleKind::parse(k.name()), k);
        }
        for s in SiKind::ALL {
            assert_eq!(RuleKind::parse(s.name()), RuleKind::SignalIntegrity(*s));
        }
        assert_eq!(RuleKind::parse("clearance"), RuleKind::Clearance);
        assert_eq!(RuleKind::parse("FooBar"), RuleKind::Other("FooBar".into()));
        assert_eq!(RuleKind::ModifiedPolygon.name(), "UnpouredPolygon");
    }
}
