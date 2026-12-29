//! Optional mixed-sheet header only. The legacy request reader does not call this.
use crate::unit::UnitOptions;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnitWire {
    #[default]
    Legacy,
    V1,
}

impl UnitWire {
    /// Call after capability negotiation. A Mek-only request never has this row.
    pub fn header(self, mixed: bool, options: UnitOptions) -> Option<&'static str> {
        match (self, mixed, options.tacops_vehicle_effective) {
            (Self::Legacy, ..) | (_, false, _) => None,
            (Self::V1, true, false) => Some("UNITS\t1"),
            (Self::V1, true, true) => Some("UNITS\t1\ttacops_vehicle_effective=1"),
        }
    }

    /// Accept a single complete line without its newline. No implicit downgrade.
    pub fn read(self, row: Option<&str>) -> Result<Option<UnitOptions>, &'static str> {
        match (self, row) {
            (_, None) => Ok(None),
            (Self::Legacy, Some(_)) => Err("mixed sheets disabled"),
            (Self::V1, Some("UNITS\t1")) => Ok(Some(UnitOptions::default())),
            (Self::V1, Some("UNITS\t1\ttacops_vehicle_effective=1")) => Ok(Some(UnitOptions {
                tacops_vehicle_effective: true,
            })),
            _ => Err("unsupported or malformed UNITS header"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_requires_mixed_roster_and_opt_in() {
        for flag in [false, true] {
            let options = UnitOptions {
                tacops_vehicle_effective: flag,
            };
            assert_eq!(UnitWire::default().header(true, options), None);
            assert_eq!(UnitWire::V1.header(false, options), None);
            let header = UnitWire::V1.header(true, options);
            assert_eq!(UnitWire::V1.read(header), Ok(Some(options)));
            assert!(UnitWire::Legacy.read(header).is_err());
        }
        assert_eq!(UnitWire::V1.read(None), Ok(None));
        assert!(UnitWire::V1.read(Some("UNITS\t2")).is_err());
        assert!(UnitWire::V1.read(Some("UNITS\t1\tunknown=1")).is_err());
    }
}
