//! Method names as numbers, so a call dispatches on an integer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

macro_rules! names {
    ($($id:ident = $text:literal),* $(,)?) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u16)]
        enum Index { $($id),* }
        $(pub const $id: u16 = Index::$id as u16;)*
        const NAMES: &[&str] = &[$($text),*];
    };
}

names! {
    ADD = "add", ALL = "all", ANY = "any", AT = "at", CHARS = "chars", CHUNK = "chunk",
    COLLECT = "collect", COMPACT = "compact", CONTAINS = "contains", COUNT = "count",
    COUNT_MATCHES = "count_matches", CUMSUM = "cumsum", DIFFERENCE = "difference", DROP = "drop", DROP_WHILE = "drop_while", ENDS_WITH = "ends_with",
    ENUMERATE = "enumerate", FILTER = "filter", FIND = "find", FIND_ALL = "find_all", FIRST = "first",
    FLAT_MAP = "flat_map", FLATTEN = "flatten", GET = "get", GROUP_BY = "group_by", HAS = "has",
    INDEX_OF = "index_of", INTERSECT = "intersect", INTERVAL = "interval", ITEMS = "items", JOIN = "join", KEYS = "keys", KIND = "kind", LAST = "last", LEFT_JOIN = "left_join",
    LINES = "lines", LIST = "list", LOWER = "lower", MAP = "map", MATCHES = "matches", MAX = "max",
    MAX_BY = "max_by", MEAN = "mean", MEDIAN = "median", MIN = "min", MIN_BY = "min_by", NAMES_ = "names", PAD_END = "pad_end",
    PAD_START = "pad_start", PAIRS = "pairs", PUSH = "push", QUANTILE = "quantile", REDUCE = "reduce", REMOVE = "remove",
    REPEAT = "repeat", REPLACE = "replace", REVERSE = "reverse", ROWS = "rows", SCAN = "scan", SD = "sd", SEARCH = "search",
    SHUFFLE = "shuffle", SORT = "sort", SPLIT = "split", STARTS_WITH = "starts_with", STREAM = "stream", STRIDE = "stride", SUM = "sum",
    SUM_BY = "sum_by", TAKE = "take", TAKE_WHILE = "take_while", TALLY = "tally", TEXT = "text",
    TITLE = "title", TRIM = "trim", TRIM_END = "trim_end", TRIM_START = "trim_start", UNIQUE = "unique",
    UNION = "union", UPPER = "upper", VALUES = "values", WINDOWS = "windows", WITH = "with", WORDS = "words", ZIP = "zip",
}

struct Table {
    names: Vec<Rc<str>>,
    ids: HashMap<Rc<str>, u16>,
}

thread_local! {
    static TABLE: RefCell<Table> = RefCell::new({
        let names: Vec<Rc<str>> = NAMES.iter().map(|n| Rc::from(*n)).collect();
        let ids = names.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
        Table { names, ids }
    });
}

/// The number of a name, or None once a program has used 65,536 of them.
pub fn id(name: &str) -> Option<u16> {
    TABLE.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(id) = t.ids.get(name) {
            return Some(*id);
        }
        let id = u16::try_from(t.names.len()).ok()?;
        let name: Rc<str> = name.into();
        t.names.push(name.clone());
        t.ids.insert(name, id);
        Some(id)
    })
}

pub fn name(id: u16) -> Rc<str> {
    TABLE.with(|t| t.borrow().names[id as usize].clone())
}
