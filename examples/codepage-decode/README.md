# codepage-decode

Decode decimal bytes using `insim_core::string::codepages::to_lossy_string`.
The input is truncated at the first NUL byte before decoding, as expected for LFS strings.
No LFS connection is needed.

Run the built-in sample:

```sh
cargo run -p codepage-decode
```

Or supply bytes separated by commas or spaces:

```sh
cargo run -p codepage-decode -- '92, 94, 74, 92, 94, 75, 92, 94, 76, 92, 0'
cargo run -p codepage-decode -- 94 76 233 0
```

Output includes the translated text and its Rust debug representation so backslashes
and other escaped characters are visible. LFS escape sequences and colours are left
as returned by the codepage decoder.
