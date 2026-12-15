pub mod scroll_list;
mod toolbox;

pub(crate) use toolbox::{Toolbox, ToolboxMsg};

pub(crate) fn reduce_message(state: &mut crate::State, msg: ToolboxMsg) -> Option<crate::Command> {
    toolbox::reduce(state, msg)
}
