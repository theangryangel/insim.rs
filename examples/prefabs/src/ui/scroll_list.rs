use std::{cell::Cell, marker::PhantomData};

use insim::insim::BtnStyle;
use insim_extra::ui::{self, Component, Effects, Ui};

pub const PAGE_SIZE: usize = 15;

#[derive(Debug)]
pub struct ScrollList<Item> {
    offset: usize,
    filter: String,
    last_filtered_count: Cell<usize>,
    _marker: PhantomData<Item>,
}

impl<Item> Default for ScrollList<Item> {
    fn default() -> Self {
        Self {
            offset: 0,
            filter: String::new(),
            last_filtered_count: Cell::new(0),
            _marker: PhantomData,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ScrollMsg {
    Up,
    Down,
    Filter(String),
    ItemClicked(usize),
}

pub struct ScrollListProps<'a, Item> {
    pub items: &'a [Item],
    pub label: fn(&Item) -> &str,
}

impl<Item: Send + Sync + 'static> Component for ScrollList<Item> {
    type Msg = ScrollMsg;
    type Out = usize;
    type Props<'a> = ScrollListProps<'a, Item>;

    fn update(&mut self, msg: ScrollMsg) -> Effects<ScrollMsg, usize> {
        match msg {
            ScrollMsg::Up => self.offset = self.offset.saturating_sub(1),
            ScrollMsg::Down => {
                if self.offset + PAGE_SIZE < self.last_filtered_count.get() {
                    self.offset += 1;
                }
            },
            ScrollMsg::Filter(text) => {
                self.filter = text;
                self.offset = 0;
            },
            ScrollMsg::ItemClicked(idx) => return Effects::new().emit(idx),
        }
        Effects::none()
    }

    fn render(&self, props: Self::Props<'_>, _: &mut Ui<'_, ScrollMsg>) -> ui::Node<ScrollMsg> {
        let needle = self.filter.to_lowercase();
        let filtered: Vec<(usize, &Item)> = props
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| (props.label)(item).to_lowercase().contains(&needle))
            .collect();

        let len = filtered.len();
        self.last_filtered_count.set(len);
        let offset = self.offset.min(len.saturating_sub(PAGE_SIZE));
        let end = (offset + PAGE_SIZE).min(len);

        let filter_label = if self.filter.is_empty() {
            "Filter...".to_string()
        } else {
            format!("Filter: {}", self.filter)
        };
        let filter_input = ui::typein(
            filter_label,
            BtnStyle::default().dark().white(),
            64,
            ScrollMsg::Filter,
        )
        .block()
        .h(5);

        let item_col = ui::col(filtered[offset..end].iter().map(|(idx, item)| {
            ui::clickable(
                (props.label)(item),
                BtnStyle::default().dark().white().align_left(),
                ScrollMsg::ItemClicked(*idx),
            )
            .key(format!("prefab-{idx}"))
            .h(5)
        }))
        .flex_grow(1);

        let items_row = if len <= PAGE_SIZE {
            item_col
        } else {
            let arrow = |sym: &'static str, key: &'static str, enabled: bool, msg: ScrollMsg| {
                let node = if enabled {
                    ui::clickable(sym, BtnStyle::default().dark().white(), msg)
                } else {
                    ui::text(sym, BtnStyle::default().dark().grey())
                };
                node.key(key).h(5)
            };

            let sidebar = ui::col([
                arrow("\u{25b2}", "scroll-up", offset > 0, ScrollMsg::Up),
                ui::text(
                    format!("{}/{}", offset + 1, len.saturating_sub(PAGE_SIZE) + 1),
                    BtnStyle::default().white(),
                )
                .key("scroll-indicator")
                .h(5),
                arrow(
                    "\u{25bc}",
                    "scroll-down",
                    offset + PAGE_SIZE < len,
                    ScrollMsg::Down,
                ),
            ])
            .w(8);

            ui::row([item_col, sidebar]).gap(1)
        };

        ui::col([filter_input, items_row]).gap(1)
    }
}
