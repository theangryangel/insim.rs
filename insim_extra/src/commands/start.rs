//! Grid start order (`/start`).

use insim::insim::Mst;

/// How the grid is ordered at the start of a race (`/start`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StartOrder {
    /// The order drivers joined in.
    Fixed,
    /// The last race's finishing order.
    #[default]
    Finish,
    /// The last race's finishing order, reversed.
    Reverse,
    /// Shuffled.
    Random,
}

impl StartOrder {
    /// The host command that sets it, such as `/start finish`.
    pub fn to_command(self) -> String {
        let order = match self {
            Self::Fixed => "fixed",
            Self::Finish => "finish",
            Self::Reverse => "reverse",
            Self::Random => "random",
        };
        format!("/start {order}")
    }

    /// The [`Mst`] packet that sets this start order.
    pub fn to_mst(self) -> Mst {
        Mst::new(self.to_command())
    }
}

impl From<StartOrder> for Mst {
    fn from(order: StartOrder) -> Self {
        order.to_mst()
    }
}
