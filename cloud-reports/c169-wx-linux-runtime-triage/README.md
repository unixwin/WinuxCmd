# C169 — UNVERIFIED-BY-CAPTAIN

**1,990 tests, 1,701 passed, 289 failed on the default host.** Three tmpfs runs reproduced C130’s 1,702 passed and 288 failed. Only `chmod::tests::recursive_preorder` changed.

## What to investigate first

- **15 failures across five measured divergences.** The listing commands can show a different directory from the one supplied by the caller. The checksum command can silently read a local file instead of the null device. The remaining differences concern directory diagnostics and pathname handling.
- **132 failures share two missing metadata implementations.** Ranks 6 and 7 block later assertions. Implementing metadata alone would not guarantee 132 passes.
- **Two root-guard failures need a Linux contract decision.** Rank 21 shows recursive chmod and chown accepting a configured shell root. The probes operate only on temporary trees. The result says nothing about a walk of the real system root.

## Reconciliation

The remote `unixwin/WinuxCmd` branch `codex/c130-wx-linux-build` resolved to `3a715c8339ea98def9dcadcf3a2641c562f19d61`, matching the recorded prefix. I created `codex/c169-wx-linux-runtime-triage` directly from that commit. Its tree has no `cloud-reports/` entry. The historical raw names, command flags and scratch filesystem therefore remain unconfirmed. I used the Linux library target that runs exactly 1,990 tests and checked the package invocation as well. The 288 match is numerical. The test-by-test comparison below is between C169 runs. Main could not supply a runnable baseline in C130.

The host ran Debian 13, Linux 6.18.64 x86_64, uid 1000, Rust 1.101.0 (4fe83d837), Cargo 1.101.0 (6b5fa4792), C.UTF-8, five available CPUs, USER=agent and no USERNAME. The working directory was `rust2`. The baseline command was `cargo test -p winux-cmds --lib`. Each run had 1,990 distinct names, zero ignored and zero filtered.

| Runs | Change from baseline | Passed | Failed | Name comparison with R1 |
|---|---|---:|---:|---|
| R1–R3 | Default /tmp, overlay | 1,701 | 289 | Identical |
| R4 | TMPDIR=/dev/shm, tmpfs, `-- --test-threads=1` | 1,702 | 288 | Only recursive_preorder passed instead |
| R5 | TMPDIR=/tmp | 1,701 | 289 | Identical |
| R6–R7 | TMPDIR=/dev/shm, default threads | 1,702 | 288 | Same as R4 |
| R8 | USERNAME=agent, default /tmp | 1,705 | 285 | Only the four rank 14 tests passed instead |
| R9 | `-- --test-threads=4` | 1,701 | 289 | Identical |
| R10 | `cargo test -p winux-cmds` | 1,701 | 289 | Same library suite, Cargo stopped on failure |

The scratch path comes from `std::env::temp_dir()` in `winux-core/src/lib.rs:585–599`. Holding test concurrency constant while changing TMPDIR reproduced the one-name difference. Two additional paired `--exact` runs failed on overlay and passed on tmpfs. With the default identity environment, both filesystems yielded the same 288 other failures. The scratch dependency accounts for the observed +1 without branch drift. It cannot establish what C130’s historical host used.

**Contamination check.** I ran each of the 289 names twice individually with the unmodified library test executable, from the package directory, using `--exact`. All 578 invocations reported one failure each. I also reran all 15 divergence tests twice through Cargo with `-- --exact`. The standalone top five comparisons agreed across three executions after accounting for the random directory in realpath output. No single-run-only failures appeared. There is no flake-suspect cluster.

## Evidence and replay

- [Exact names](failures.txt) are sorted with LF endings. [Failure matrix](failures.tsv) assigns each name to a single rank, includes R1–R10, both isolated runs (F = failed, P = passed), the panic site relative to `rust2/crates` and the R1 panic message as JSON. [Run records](runs.txt) contain the libtest totals, list hashes and additional exact-test outcomes.
- [Standalone cases](repro.py) run in new temporary directories. [Rust probe](probe.rs) exercises public functions including the injected cwd, independent of libtest. [Captured results](observations.txt) show the argument vector in shell notation, then exit code, stdout bytes and stderr bytes. WX is the repository driver. API is the standalone Rust caller. GNU uses bare argv[0] and a fixed executable path. All standalone processes use LC_ALL=C, TZ=UTC0 and umask 022. The identity and group probes explicitly vary USERNAME.
- The GNU FTP host returned HTTP 403. The [original source archive](https://archive.ubuntu.com/ubuntu/pool/main/c/coreutils/coreutils_9.4.orig.tar.xz) from the Ubuntu pool has **SHA-256 `ea613a4cf44612326e917201bbbcdfbd301de21ffc3b59b6e5c07e040b275e52`**, exactly the supplied upstream digest. I extracted that tarball alone, ran `./configure --disable-nls --without-selinux` and `make -j4` as an ordinary user. Comparisons use its unpatched `src/` binaries. No distribution patches or packaged binaries enter the oracle.

From the repository root on Linux with Rust, Python 3 and GNU build tools available, run the following in a shell with Cargo on PATH. The first command block builds the caller and reference outside the checkout.

```sh
D="$PWD/cloud-reports/c169-wx-linux-runtime-triage"
B=$(mktemp -d)
sh "$D/build.sh" "$B"
url=https://archive.ubuntu.com/ubuntu/pool/main/c/coreutils/coreutils_9.4.orig.tar.xz
curl -fLsS "$url" -o "$B/coreutils-9.4.tar.xz"
(cd "$B" && sh "$D/gnu.sh" coreutils-9.4.tar.xz)
G="$B/coreutils-9.4/src"
python3 "$D/repro.py" "$B" "$G"
```

To repeat the suite and compare failure sets, keep those variables. Cargo exits 101 on these failing runs. The checker requires complete 1,990-test output.

```sh
(cd rust2 && cargo test -p winux-cmds --lib) >"$B/default.log" 2>&1 || test "$?" = 101
(cd rust2 && TMPDIR=/dev/shm cargo test -p winux-cmds --lib) >"$B/tmpfs.log" 2>&1 || test "$?" = 101
python3 "$D/check.py" "$B/default.log" "$B/tmpfs.log"
(cd rust2 && cargo test -p winux-cmds --lib chmod::tests::recursive_preorder -- --exact)
```

## Ranked clusters

I assigned the first demonstrated cause for each failing assertion. A named non-Windows stub takes precedence when it explains the failure. A Windows fixture that fails before the relevant behavior is reached is counted against that fixture. Additional problems behind a blocked operation are unmeasured.

PRODUCT-DIVERGENCE comes first. Within that group and then over all remaining clusters, the score is size × estimated confidence that the failure represents a real Linux product problem. Ties use larger size, then case key. These are judgment weights. Direct evidence generally gets 99%, the long-path helper 95% because the CLI also hits a stub, group lookup 90%, identity 85%, the unresolved guard 65% and session enumeration 30% because GNU also sees no session. Tests contradicted only by their own host assumptions get zero. Scores measure likely product impact by test count, without a severity multiplier.

| Rank | Cluster | Size | Classification | One-line root cause | Score |
|---:|---|---:|---|---|---:|
| 1 | Listing in the wrong directory | 8 | PRODUCT-DIVERGENCE | The Unix listing code ignores the caller’s working directory. | 7.92 |
| 2 | Directory read errors | 4 | PRODUCT-DIVERGENCE | Four commands lose EISDIR when reading an open directory. | 3.96 |
| 3 | Null device routing | 1 | PRODUCT-DIVERGENCE | A Linux device path is redirected to a local file named NUL. | 0.99 |
| 4 | Trailing slash on a file | 1 | PRODUCT-DIVERGENCE | The fallback probes a backslash-joined path and accepts a regular file as a directory. | 0.99 |
| 5 | Long POSIX paths | 1 | PRODUCT-DIVERGENCE | The extended-path helper turns an absolute Linux name into one oversized component. | 0.95 |
| 6 | Copy and move metadata | 73 | BACKEND-MISSING | The shared cp and mv backend reports every source or destination missing. | 72.27 |
| 7 | Shared file metadata | 59 | BACKEND-MISSING | A second metadata stub hides real operands from six command families. | 58.41 |
| 8 | FIFO creation | 14 | BACKEND-MISSING | mkfifo and mknod share an unconditional creation error. | 13.86 |
| 9 | Disk usage | 12 | BACKEND-MISSING | du substitutes zero for both file length and allocated blocks. | 11.88 |
| 10 | File creation in touch | 10 | BACKEND-MISSING | touch reaches an unconditional create failure, even for existing references. | 9.90 |
| 11 | Hard link creation | 8 | BACKEND-MISSING | ln cannot create even a fresh hard link. | 7.92 |
| 12 | Ownership lookup | 7 | BACKEND-MISSING | chgrp and chown cannot read the file’s owner or group. | 6.93 |
| 13 | Local time conversion | 5 | BACKEND-MISSING | Missing wall-clock conversion rejects otherwise valid dates. | 4.95 |
| 14 | Missing USERNAME | 4 | ENVIRONMENT | Four tests depend on a Windows environment variable absent from this host. | 3.40 |
| 15 | Standard input metadata | 3 | BACKEND-MISSING | wc cannot distinguish a pipe from a redirected file for padding. | 2.97 |
| 16 | Link replacement | 3 | BACKEND-MISSING | ln cannot remove an existing regular destination. | 2.97 |
| 17 | Group membership | 3 | BACKEND-MISSING | The account fallback cannot enumerate group memberships. | 2.70 |
| 18 | Machine architecture | 2 | BACKEND-MISSING | uname always returns unknown for the machine. | 1.98 |
| 19 | Copy target diagnostics | 2 | BACKEND-MISSING | cp maps even a genuine missing target to Invalid argument. | 1.98 |
| 20 | Timestamp writes | 2 | BACKEND-MISSING | Fixture setup cannot set file times. | 1.98 |
| 21 | Configured shell root | 2 | UNKNOWN | The recursive guard misses an injected POSIX root. | 1.30 |
| 22 | Physical page count | 1 | BACKEND-MISSING | getconf reports zero physical pages. | 0.99 |
| 23 | In-place permissions | 1 | BACKEND-MISSING | sed drops read-only permissions during file replacement. | 0.99 |
| 24 | Session enumeration | 2 | BACKEND-MISSING | who always returns no sessions, even when a row is expected. | 0.60 |
| 25 | Drive-based glob fixtures | 19 | TEST-ASSUMES-WINDOWS | The fixture requires a drive letter in a Linux temporary path. | 0.00 |
| 26 | Windows executable resolution | 15 | TEST-ASSUMES-WINDOWS | The fixtures expect PE or script dispatch without Unix execute permission. | 0.00 |
| 27 | Windows helper programs | 11 | TEST-ASSUMES-WINDOWS | The tests launch cmd, ping.exe or mklink on Linux. | 0.00 |
| 28 | Windows path identities | 6 | TEST-ASSUMES-WINDOWS | The tests treat drive and UNC spellings as native absolute roots. | 0.00 |
| 29 | Missing link fixtures | 5 | TEST-ASSUMES-WINDOWS | Windows-only setup skips link creation but leaves the assertions active. | 0.00 |
| 30 | Backslash separators | 3 | TEST-ASSUMES-WINDOWS | The tests require Windows path separators in operands and output. | 0.00 |
| 31 | Sibling traversal order | 1 | ENVIRONMENT | The asserted sibling order depends on the scratch filesystem. | 0.00 |
| 32 | Windows temporary base | 1 | TEST-ASSUMES-WINDOWS | The test requires a Windows fallback for an empty environment. | 0.00 |

## Cluster evidence

Source references are under `rust2/crates/winux-cmds/src` unless the crate is named. Each command below selects one independent case from the replay block. Byte strings include the terminating newline where present.

### 1. Listing in the wrong directory

**PRODUCT-DIVERGENCE · 8 tests · 99% product confidence**

In `ls.rs:2098–2107`, `api_path` discards `ctx` and returns the operand. The library contract in `lib.rs:425–439` supplies the cwd explicitly. With process entries `a` and `logical`, inject `logical` containing only `inside`. Run GNU with its actual cwd set to that directory. All three listing names show the parent instead. The wildcard control expands to `inside` before lookup, so the failure occurs after expansion. The six dir tests fail before their format expectations can establish a quoting or layout defect.

```sh
python3 "$D/repro.py" "$B" "$G" cwd
```

**GNU coreutils 9.4 differential**

```text
API probe ctx ls -1 => 0 b'a\nlogical\n' b''
GNU ls -1 => 0 b'inside\n' b''
API probe ctx dir -1 => 0 b'a\nlogical\n' b''
GNU dir -1 => 0 b'inside\n' b''
API probe ctx vdir -1 => 0 b'a\nlogical\n' b''
GNU vdir -1 => 0 b'inside\n' b''
API probe ctx ls 'in*' => 2 b'' b"ls: cannot access 'inside': No such file or directory\n"
GNU ls inside => 0 b'inside\n' b''
```

**Failing tests**

```text
dir::tests::dir_and_vdir_default_to_escape_quoting
dir::tests::dir_and_vdir_explicit_quoting_beats_the_escape_default
dir::tests::dir_and_vdir_list_files_with_expected_defaults
dir::tests::issue1922_dir_default_format_is_unchanged
dir::tests::issue1922_vdir_long_format_is_a_default_not_an_override
dir::tests::issue1922_vdir_zero_falls_back_to_one_per_line
ls::tests::issue1922_listing_output_is_identical_across_names
run_tests::host_expand_wildcards_opt_out_stops_secondary_globbing
```

### 2. Directory read errors

**PRODUCT-DIVERGENCE · 4 tests · 99% product confidence**

On Linux the open succeeds and the read fails. The branches in `digestsum.rs:684–704`, `fold.rs:302–326` and `paste.rs:174–180,427` emit generic read errors and only recover the specific reason on open failure. The reference names both the operand and the error. All four exit 1. The separate fmt case reaches a failed metadata probe.

```sh
python3 "$D/repro.py" "$B" "$G" read
```

**GNU coreutils 9.4 differential**

```text
WX driver sha1sum d => 1 b'' b'sha1sum: d: read error\n'
GNU sha1sum d => 1 b'' b'sha1sum: d: Is a directory\n'
WX driver b2sum d => 1 b'' b'b2sum: d: read error\n'
GNU b2sum d => 1 b'' b'b2sum: d: Is a directory\n'
WX driver fold d/.. => 1 b'' b'fold: read error: d/..\n'
GNU fold d/.. => 1 b'' b'fold: d/..: Is a directory\n'
WX driver paste d/.. => 1 b'' b'paste: read error\n'
GNU paste d/.. => 1 b'' b'paste: d/..: Is a directory\n'
```

**Failing tests**

```text
digestsum::tests::wave6_missing_and_directory
digestsum::tests::zero_terminator_and_errors
fold::tests::issue1872_dotdot_directory_operand
paste::tests::issue1872_dotdot_directory_operand
```

### 3. Null device routing

**PRODUCT-DIVERGENCE · 1 test · 99% product confidence**

The BSD checksum arithmetic passes on stdin. `cksum.rs:662–681` uses `fsutil::resolve`, which accepts the unconditional device fold in `winux-core/src/path.rs:189–192,760`. The second pair adds a regular file named `NUL` containing `ABC`. Only WX changes. This can silently checksum unrelated data.

```sh
python3 "$D/repro.py" "$B" "$G" nul
```

**GNU coreutils 9.4 differential**

```text
WX driver cksum -a bsd /dev/null => 1 b'' b'cksum: /dev/null: No such file or directory\n'
GNU cksum -a bsd /dev/null => 0 b'00000     0 /dev/null\n' b''
WX driver cksum -a bsd /dev/null => 0 b'16500     1 /dev/null\n' b''
GNU cksum -a bsd /dev/null => 0 b'00000     0 /dev/null\n' b''
```

**Failing tests**

```text
cksum::tests::bsd_sysv_forms
```

### 4. Trailing slash on a file

**PRODUCT-DIVERGENCE · 1 test · 99% product confidence**

For `realpath a/` with a regular file, canonicalization fails. In `canon.rs:215–260` the fallback canonicalizes the parent but appends a literal backslash and the last component. Linux metadata misses that leaf. The command prints success even though GNU requires a directory. The temporary prefix in the capture is literal and changes per run.

```sh
python3 "$D/repro.py" "$B" "$G" slash
```

**GNU coreutils 9.4 differential**

```text
WX driver realpath a/ => 0 b'/tmp/c169-fixture-2xjq7v8v/a\n' b''
GNU realpath a/ => 1 b'' b'realpath: a/: Not a directory\n'
```

**Failing tests**

```text
realpath::trailing_tests::trailing_separator_on_existing_file_is_not_a_directory
```

### 5. Long POSIX paths

**PRODUCT-DIVERGENCE · 1 test · 95% product confidence**

The test fails in fixture setup at `cp/tests.rs:1118–1119`, **before** command dispatch. The same public helper is used in `cp/copy.rs:103–111`. At 240 bytes `cp/winfs.rs:1045–1084` rewrites separators and adds a Win32 prefix. With 230 n’s plus `.txt`, the native file exists, but the helper produces a relative name and errno 36 (ENAMETOOLONG). The probe isolates this from the additional metadata stub that also blocks short copies. GNU copies these four bytes using the identical native operand. The command comparison alone would not isolate the conversion.

```sh
python3 "$D/repro.py" "$B" "$G" long
```

**GNU coreutils 9.4 differential**

```text
API probe long nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn.txt => 0 b'native=true api_absolute=false error=Some(36)\n' b''
WX driver cp nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn.txt out => 1 b'' b"cp: cannot stat 'nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn.txt': No such file or directory\n"
WX out exists False
GNU cp nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn.txt out => 0 b'' b''
GNU out b'LONG'
```

**Failing tests**

```text
cp::tests::long_source_path_copies_through_the_verbatim_form
```

### 6. Copy and move metadata

**BACKEND-MISSING · 73 tests · 99% product confidence**

In `cp/winfs.rs:964–980,1165`, `imp::meta` and `find_record` always return `Err(2)`, `attributes` returns `None`. See `cp.rs:151,221,278–319`, `cp/copy.rs:114` and `mv.rs:551–571`. Even a freshly written five-byte source cannot be statted. Destination selection and same-file detection fail before copying, prompting, moving, translating the intended error or preserving attributes. Both cp and mv have further unimplemented operations. This count describes the first obstruction.

```sh
python3 "$D/repro.py" "$B" "$G" copy
```

**Failing tests**

```text
cp::tests::all_zero_file_keeps_its_length_with_default_options
cp::tests::attributes_only_creates_empty_destination
cp::tests::backup_numbered_increments
cp::tests::backup_simple_and_suffix
cp::tests::copies_file_bytes
cp::tests::copies_into_directory_and_multiple_sources
cp::tests::dev_null_source_and_destination
cp::tests::directory_into_itself_is_refused
cp::tests::directory_source_onto_non_directory_is_refused
cp::tests::duplicate_source_warns_and_copies_once
cp::tests::empty_operands_are_paths_not_missing_operands
cp::tests::force_backup_of_self_keeps_both_names
cp::tests::hard_link_copy_reports_same_file
cp::tests::hard_link_copy_shares_identity
cp::tests::injected_catalog_renders_without_changing_english_fallback
cp::tests::interactive_and_no_clobber_are_last_wins
cp::tests::interactive_refusal_returns_one
cp::tests::interactive_yes_overwrites
cp::tests::multi_source_to_non_directory_is_a_target_error
cp::tests::no_clobber_and_backup_are_mutually_exclusive
cp::tests::no_clobber_same_file_reports_not_replacing
cp::tests::no_clobber_skip_inside_directory_target_reports_joined_path
cp::tests::no_clobber_skip_reports_not_replacing
cp::tests::no_clobber_skips_existing_and_copies_new
cp::tests::no_target_directory_treats_dest_as_file
cp::tests::nonexistent_trailing_slash_dest_reports_enotdir_with_original_operand
cp::tests::parents_grafts_source_path_below_destination
cp::tests::preserve_links_keeps_hard_link_group
cp::tests::preserve_timestamps_and_read_only_mode
cp::tests::recursive_copy_creates_tree
cp::tests::recursive_into_existing_directory_uses_basename
cp::tests::recursive_without_dash_r_omits_directory
cp::tests::reflink_always_with_default_sparse_fails_like_gnu
cp::tests::relative_symbolic_link_outside_cwd_is_refused
cp::tests::same_file_is_refused
cp::tests::sparse_always_to_device_destinations_still_succeeds
cp::tests::suffix_alone_does_not_enable_backup
cp::tests::symbolic_link_copy_needs_developer_mode
cp::tests::target_directory_option_copies_all_sources
cp::tests::trailing_slash_dest_distinguishes_missing_parent_and_file_ancestor
cp::tests::trailing_zero_run_survives_default_options
cp::tests::trailing_zero_run_survives_sparse_always
cp::tests::two_sources_same_basename_refuse_the_second
cp::tests::update_all_after_no_clobber_does_not_restore_copying
cp::tests::update_copies_only_when_source_is_newer
cp::tests::update_none_skips_silently
cp::tests::verbose_messages_match_gnu_shape
cp::tests::verbose_recursive_announces_directories_and_files
mv::tests::backing_up_might_destroy_source
mv::tests::backup_renames_the_destination
mv::tests::backup_suffix_is_honored
mv::tests::backup_verbose_mentions_the_backup
mv::tests::case_rename_of_a_file_works
mv::tests::dir_onto_non_dir_is_refused
mv::tests::force_replaces_the_destination
mv::tests::hard_link_pair_is_the_same_file
mv::tests::interactive_decline_and_accept
mv::tests::into_itself_is_refused
mv::tests::just_created_destination_is_not_overwritten
mv::tests::last_wins_interactive_family
mv::tests::moves_a_directory_with_contents
mv::tests::moves_into_a_directory
mv::tests::no_clobber_skips_and_reports
mv::tests::non_dir_onto_dir_is_refused
mv::tests::renames_a_file
mv::tests::same_file_is_refused
mv::tests::same_file_through_dot
mv::tests::strip_trailing_slashes_renames_dir_operand
mv::tests::target_directory_moves_every_operand
mv::tests::target_directory_must_be_a_directory
mv::tests::trailing_slash_on_file_is_enotdir
mv::tests::update_only_moves_when_source_is_newer
mv::tests::verbose_reports_the_rename
```

### 7. Shared file metadata

**BACKEND-MISSING · 59 tests · 99% product confidence**

The separate `fs_win::imp::file_meta` in `fs_win.rs:1922–1929` always returns `Err(2)`. This blocks rm’s lstat and option hint (`rm.rs:757,1131`), the host prompt, stat including the .exe retry, cpio source collection (`cpio.rs:2433,3477`), wc width calculation (`wc.rs:1937`), touch’s slash probe (`touch.rs:469`) and fmt’s directory check (`fsutil.rs:146–150`, `fmt.rs:1022`). The cpio numeric override test ignores the initial archive status, so extraction has no member to chown. In wc the data are counted but the size basis is missing. In rm even the shell-root test fails at lstat before its guard.

```sh
python3 "$D/repro.py" "$B" "$G" meta
```

**Failing tests**

```text
cpio::tests::append_needs_the_same_format
cpio::tests::bin_and_odc_roundtrip_through_extraction
cpio::tests::copy_out_errors_and_names
cpio::tests::copy_pass_reports_blocks_and_skips_dot
cpio::tests::explicit_bin_roundtrips
cpio::tests::owner_spec_sets_header_ids
cpio::tests::sparse_extract_and_pass_preserve_holes_and_length
cpio::tests::unmapped_numeric_override_does_not_silently_succeed
fmt::tests::issue1872_dotdot_directory_operand_is_read_error
rm::tests::bulk_prompt_once
rm::tests::clear_readonly_does_not_follow_symlinks
rm::tests::dash_operand_and_hyphen_hint
rm::tests::deep_tree_and_R_alias
rm::tests::dir_link_removed_as_link
rm::tests::dir_option_removes_only_empty
rm::tests::directory_refusal_without_recursive
rm::tests::dot_and_dotdot_refusal
rm::tests::empty_operand_is_enoent_not_missing_operand
rm::tests::file_link_removed_as_link
rm::tests::interactive_decline_keeps_parent
rm::tests::interactive_dir_prompt_sequence
rm::tests::interactive_empty_dir_and_nested
rm::tests::interactive_file_prompts
rm::tests::interactive_option_forms
rm::tests::last_wins_prompt_flags
rm::tests::preserve_root_option_errors
rm::tests::readonly_file_prompts_on_tty_stdin
rm::tests::readonly_file_removed_silently_without_tty
rm::tests::readonly_prompt_under_i_uses_wp_noun
rm::tests::recursive_continues_after_child_failure
rm::tests::recursive_on_dir_link_removes_link_only
rm::tests::recursive_tree_and_verbose_order
rm::tests::removes_a_file_and_aggregates
rm::tests::shell_root_operand_refusal
rm::tests::trailing_sep_link_dereferences_target
rm::tests::trailing_separator_semantics
rm::tests::verbose_removed_forms
run_tests::host_stdin_tty_gates_the_rm_write_protect_prompt
stat::tests::bare_exe_operand_resolves
stat::tests::default_and_terse_shape
stat::tests::dev_null_is_character_special
stat::tests::empty_file_reports_regular_empty_file
stat::tests::format_fields
stat::tests::issue1872_dotdot_operands
stat::tests::mode_model_exec_ext_and_device
stat::tests::multi_files_and_errors
stat::tests::printf_escapes_gnu_print_it
stat::tests::printf_mode
stat::tests::synthesized_devices_are_char_special
touch::tests::trailing_separator_and_glob
wc::tests::default_counts_pad_from_the_file_size
wc::tests::directory_operand_zero_row_and_seven_column_floor
wc::tests::failed_stat_does_not_force_the_seven_column_floor
wc::tests::missing_operand_keeps_the_other_rows
wc::tests::multiple_files_and_totals_row
wc::tests::single_count_single_file_has_width_one
wc::tests::total_never_and_always
wc::tests::total_row_takes_the_max_line_length
wc::tests::width_is_the_bytes_total_digit_count
```

### 8. FIFO creation

**BACKEND-MISSING · 14 tests · 99% product confidence**

In `mkfifo.rs:348–355`, `imp::attributes` always returns `None` and `imp::create_fifo` returns 1. `mknod.rs:37,336` imports that same implementation. No object is made and the same generic reason replaces missing-parent and existing-name errors. GNU creates a FIFO in the same scratch directory.

```sh
python3 "$D/repro.py" "$B" "$G" fifo
```

**Failing tests**

```text
mkfifo::tests::attached_short_value
mkfifo::tests::context_after_dashdash_is_a_name
mkfifo::tests::context_warns_but_creates
mkfifo::tests::empty_operand_is_enoent_not_cwd
mkfifo::tests::existing_names_fail_with_rc1
mkfifo::tests::missing_parent_is_enoent
mkfifo::tests::multiple_names_and_mixed_failure
mknod::tests::context_warn_on_fifo
mknod::tests::create_failure_follows_quotef
mknod::tests::exists_wording_follows_quotef
mknod::tests::fifo_via_marker
mknod::tests::missing_parent_enoent
mknod::tests::mode_applies_to_fifo
mknod::tests::type_first_char_and_check_order
```

### 9. Disk usage

**BACKEND-MISSING · 12 tests · 99% product confidence**

In `du.rs:441–467,876–880,914–918`, `imp::attributes_data` returns `None` and `imp::allocated` returns 0. A five-byte file reports zero under both -b and -B1. Threshold and subtree sums inherit those zeros. The two #1748 cases create real Unix symlinks, reach their targets and report zero bytes. The four #1670 cases instead lack links.

```sh
python3 "$D/repro.py" "$B" "$G" size
```

**Failing tests**

```text
du::files0_from_tests::dereference_lx_child_dir_link_walks_target_1748
du::files0_from_tests::dereference_lx_directory_link_operand_walks_target_1748
du::tests::apparent_sizes_are_byte_exact
du::tests::block_size_forms
du::tests::default_blocks_match_cluster_allocation
du::tests::directory_post_order_and_depth
du::tests::exclude_and_threshold
du::tests::human_and_si_scaling
du::tests::separate_dirs_shape
du::tests::short_apparent_size_alias_is_accepted
du::tests::time_rows_shape
du::tests::total_and_missing_operands
```

### 10. File creation in touch

**BACKEND-MISSING · 10 tests · 99% product confidence**

In `touch.rs:529–557`, missing metadata selects `fs_win::imp::create_file` (`fs_win.rs`), which returns `Err(1)`. A fresh name fails without date syntax. The named-zone, wordy and fortnight probes reach “cannot touch”, showing parsing succeeded. The reference tests first try to stamp their reference with an epoch date. The continuation tests fail on the later valid name.

```sh
python3 "$D/repro.py" "$B" "$G" create
```

**Failing tests**

```text
touch::tests::creates_and_updates
touch::tests::dash_host_failure_propagates_and_later_operands_run
touch::tests::empty_operand_is_cannot_touch
touch::tests::gnu_grammar_residuals_1705
touch::tests::gnu_named_zones_1705
touch::tests::gnu_wordy_dates_1705
touch::tests::issue1872_dotdot_operands
touch::tests::multi_operands_continue_on_error
touch::tests::reference_anchors_relative_date
touch::tests::reference_and_select
```

### 11. Hard link creation

**BACKEND-MISSING · 8 tests · 99% product confidence**

The last hard-link operation in `ln.rs:749` calls `fs_win::imp::hard_link` (`fs_win.rs:1967–1970`), which returns `Err(1)`. The same operation succeeds with GNU. Backup cases move the old name aside and then fail on creation. The second-link test already fails on its first link.

```sh
python3 "$D/repro.py" "$B" "$G" hard
```

**Failing tests**

```text
ln::tests::backup_existing_and_numbered_pick_next_version
ln::tests::backup_interactive_prompt_first
ln::tests::backups
ln::tests::hard_link_basics
ln::tests::link_into_directory
ln::tests::second_hard_link_same_inode_reports_file_exists
ln::tests::target_directory_option
ln::tests::verbose_output
```

### 12. Ownership lookup

**BACKEND-MISSING · 7 tests · 99% product confidence**

In `chown.rs:469–472,571–575`, `get_owner_group` always returns `Err(1)`, and the link variant delegates to it. Three tests panic on the direct security-info lookup. Others fail on a real reference or before a numeric no-op (`chgrp.rs:248,724–753`). The missing SID writer would be a later hurdle.

```sh
python3 "$D/repro.py" "$B" "$G" owner
```

**Failing tests**

```text
chgrp::tests::numeric_specs_are_silent_noops
chgrp::tests::recursive_combo_and_preserve_root
chgrp::tests::reference_forms
chown::tests::from_filter
chown::tests::group_change_on_owned_file
chown::tests::named_owner_resolves_and_self_change_succeeds
chown::tests::reference_forms
```

### 13. Local time conversion

**BACKEND-MISSING · 5 tests · 99% product confidence**

In `fs_win.rs`, `imp::from_local` and `to_local` both return `None`, so even the fallback bias in `touch.rs:925–986` is unavailable. The failure is an invalid date before file creation. `find/tests.rs:293` is the negated -newermt assertion, after formatting and -mtime have passed. `find/parse.rs:877` calls the same touch parser. The standalone find probe exposes the diagnostic omitted by that assertion.

```sh
python3 "$D/repro.py" "$B" "$G" local
```

**Failing tests**

```text
find::tests::printf_times_fixed_tz
touch::tests::date_forms
touch::tests::gnu_grammar_extensions
touch::tests::gnu_stamp_leap_and_year0_1705
touch::tests::stamp_forms
```

### 14. Missing USERNAME

**ENVIRONMENT · 4 tests · 85% product confidence**

The process had USER=agent with USERNAME unset. `winsys.rs:552–568` reads only USERNAME, even when a test injects its own map. Changing just that variable to agent in run 8 turned exactly these four failures into passes. It still synthesizes uid and gid 0 for a uid 1000 process. The pass depends on the host environment and leaves those IDs unvalidated.

```sh
python3 "$D/repro.py" "$B" "$G" identity
```

**Failing tests**

```text
id::tests::default_format_shape
id::tests::zero_and_operands
logname::tests::prints_nonempty_login_name
whoami::tests::prints_user_name
```

### 15. Standard input metadata

**BACKEND-MISSING · 3 tests · 99% product confidence**

In `fs_win.rs`, `imp::stdin_meta` returns `Err(ERROR_INVALID_HANDLE)`. In `wc.rs:1917–1925,1958–1984` failed probes contribute no width. Two tests have only stdin at the failing assertion, including the locale test whose character count is correct. The mixed stdin/file test loses both size sources. Piped input reproduces width one instead of seven.

```sh
python3 "$D/repro.py" "$B" "$G" stdin
```

**Failing tests**

```text
wc::tests::chars_count_follows_lc_ctype_locale
wc::tests::repeated_dash_operands_each_contribute_stdin_size
wc::tests::stdin_width_decision_regular_file_vs_pipe
```

### 16. Link replacement

**BACKEND-MISSING · 3 tests · 99% product confidence**

The forced or confirmed replacement path reaches `remove_existing` in `ln.rs:552–590`. `fs_win::imp::delete_file` unconditionally returns `Err(1)` in `fs_win.rs`. The failing diagnostic names removal. No new link has been attempted.

```sh
python3 "$D/repro.py" "$B" "$G" unlink
```

**Failing tests**

```text
ln::tests::force_relinks_same_inode_under_a_different_name
ln::tests::interactive_force_last_wins
ln::tests::interactive_prompt
```

### 17. Group membership

**BACKEND-MISSING · 3 tests · 90% product confidence**

In `winsys.rs:562–578`, `group_names_of_user` always returns NERR_USER_NOT_FOUND and `process_identity` fabricates one group. Without USERNAME the earlier identity lookup already fails. Supplying it still leaves both groups cases red and moves id’s assertion to `id.rs:421`, which requires a space in -G output. A genuine single-group user could also violate that expectation.

```sh
python3 "$D/repro.py" "$B" "$G" groups
```

**Failing tests**

```text
groups::tests::option_grammar
groups::tests::self_line_shape
id::tests::only_selectors
```

### 18. Machine architecture

**BACKEND-MISSING · 2 tests · 99% product confidence**

Both fail on the machine field, which is x86_64 on this host. `winsys::imp::machine_arch` at `winsys.rs:528–530` always returns “unknown”. The tests also contain Windows branding, but those assertions do not cause these two failures.

```sh
python3 "$D/repro.py" "$B" "$G" arch
```

**Failing tests**

```text
uname::tests::all_prints_every_field_in_gnu_order
uname::tests::single_flags_hold_positions
```

### 19. Copy target diagnostics

**BACKEND-MISSING · 2 tests · 99% product confidence**

The target really is absent or empty. In `cp.rs:151–163` the code passes error 2 to `cp::winfs::imp::reason` (`cp/winfs.rs:1029`), which returns “Invalid argument” for every code. This failure remains distinguishable from inability to stat an existing target.

```sh
python3 "$D/repro.py" "$B" "$G" reason
```

**Failing tests**

```text
cp::tests::issue1726_empty_target_directory_is_not_the_cwd
cp::tests::target_directory_must_exist
```

### 20. Timestamp writes

**BACKEND-MISSING · 2 tests · 99% product confidence**

The `fs_win::imp::set_file_times` stub in `fs_win.rs:1950–1962` returns `Err(1)`. Both tests unwrap this result before exercising archive time restoration or stat timezone formatting. The independent Rust probe calls that setter on an existing file and prints its Result.

```sh
python3 "$D/repro.py" "$B" "$G" times
```

**Failing tests**

```text
cpio::tests::reset_access_time_restores_source_times
stat::tests::timestamps_follow_the_tz_environment
```

### 21. Configured shell root

**UNKNOWN · 2 tests · 65% product confidence**

In `fsutil.rs:657–675`, `namespace_root` calls `winux-core/src/path.rs:412` (`nativeize_base`), replacing slashes with backslashes. The result is relative on Linux and gets joined to cwd. With `__RUBASH_SHELL_ROOT` set to the temporary cwd, both calls accept “.” and exit 0. The tests expect refusal with “(same as '/')”. GNU has no equivalent for this variable. Missing evidence is a Linux host contract establishing which root that injected alias should protect. This is a safety-sensitive question. The probe uses only an isolated temporary tree.

```sh
python3 "$D/repro.py" "$B" "$G" namespace
```

**Failing tests**

```text
chmod::tests::preserve_root_refusal
chown::tests::preserve_root
```

### 22. Physical page count

**BACKEND-MISSING · 1 test · 99% product confidence**

The first failing assertion at `getconf.rs:283` requires a positive PHYS_PAGES value. `winsys::imp::phys_pages` in `winsys.rs:548–550` returns `(0, 0)`. The probe compares with the same host’s sysconf value.

```sh
python3 "$D/repro.py" "$B" "$G" pages
```

**Failing tests**

```text
getconf::tests::known_variables
```

### 23. In-place permissions

**BACKEND-MISSING · 1 test · 99% product confidence**

The non-Windows `attrs::get` and `attrs::set` in `sed/exec.rs:247–253` return None and do nothing, respectively. After editing 0444 input the content changes successfully but its mode is 0644 with umask 022. The assertion is at `sed.rs:669`.

```sh
python3 "$D/repro.py" "$B" "$G" sed
```

**Failing tests**

```text
sed::tests::in_place_with_backup_and_attributes
```

### 24. Session enumeration

**BACKEND-MISSING · 2 tests · 30% product confidence**

In `who.rs:460–463`, `enumerate_entries` always returns an empty vector. Both tests expect two lines including the heading. GNU also emits only the heading here. The stub is certain, but a real session provider could legitimately return zero on this host, so the product score is low.

```sh
python3 "$D/repro.py" "$B" "$G" sessions
```

**Failing tests**

```text
who::tests::heading_shape
who::tests::long_form_columns
```

### 25. Drive-based glob fixtures

**TEST-ASSUMES-WINDOWS · 19 tests · 0% product confidence**

In `winux-core/src/lib.rs:623` ScratchCtx::posix asserts `b[1] == b':' && b[0].is_ascii_alphabetic()`, panicking with “scratch dir is not an absolute drive path” in 18 tests before the operation under test. The remaining test (`glob.rs:290–298`) manually treats the first character as a drive and demands “/cygdrive//mp/… must expand”. A native /tmp path supplies no drive. The probe invokes the same public fixture helper directly.

```sh
python3 "$D/repro.py" "$B" "$G" glob
```

**Failing tests**

```text
cat::tests::posix_absolute_glob_operand_expands
cat::tests::unmatched_posix_glob_stays_literal
glob::tests::host_opt_out_disables_wildcard_expansion
glob::tests::literal_relative_and_unmatched_keep_their_contract
glob::tests::other_drive_dialects_expand
glob::tests::posix_absolute_pattern_expands
head::tests::posix_absolute_glob_operand_expands
mv::tests::posix_absolute_glob_source_expands
mv::tests::posix_glob_source_without_the_optin_stays_literal
sort::tests::posix_absolute_glob_operand_expands
sort::tests::unmatched_posix_glob_stays_literal
stat::tests::posix_absolute_glob_operand_expands
stat::tests::unmatched_posix_glob_stays_literal
tail::tests::literal_posix_operand_stays_literal
tail::tests::posix_absolute_glob_operand_expands
touch::tests::posix_absolute_glob_operand_expands
touch::tests::unmatched_posix_glob_stays_literal
uniq::tests::posix_absolute_glob_operand_expands
uniq::tests::unmatched_posix_glob_stays_literal
```

### 26. Windows executable resolution

**TEST-ASSUMES-WINDOWS · 15 tests · 0% product confidence**

The tests write files without execute bits and expect `Found(Image(...))`, `Found(Script { argv: … })`, `NotFound` for an interpreter, or “Exec format error”. Unix `resolve_child` checks mode & 0111 first (`childproc.rs:593–625`) and leaves shebang handling to exec. The separate shell fallback expects a PATH entry named “sh.exe” to answer “sh” (`childproc.rs:954–971`). The probe reports NotExecutable and BadFormat. GNU timeout agrees on permission denied and status 126 for a regular nonexecutable.

```sh
python3 "$D/repro.py" "$B" "$G" exec
```

**Failing tests**

```text
childproc::tests::execvp_sh_fallback_wraps_shebangless_script
childproc::tests::extensionless_path_shim_launches
childproc::tests::magic_classes
childproc::tests::shebang_bare_relative_interpreter_stays_cwd_scoped
childproc::tests::shebang_chain_argv_inner_script_once
childproc::tests::shebang_crlf_misses_the_interpreter
childproc::tests::shebang_interpreter_leaf_falls_back_to_path
childproc::tests::shebang_missing_interpreter_is_not_found
childproc::tests::shebang_overlong_first_line_still_launches
childproc::tests::shebang_overlong_line_missing_interpreter_is_not_found
childproc::tests::shebang_script_launches_through_mapper
childproc::tests::shebang_script_via_path_shadowing_prefers_the_pe
childproc::tests::shebang_two_token_interpreter_line
env::tests::plain_text_file_without_any_sh_keeps_the_126_verdict
timeout::tests::non_pe_children_report_gnu_wording
```

### 27. Windows helper programs

**TEST-ASSUMES-WINDOWS · 11 tests · 0% product confidence**

Examples are `["10", "cmd", "/c", "exit"]` with expected exit 0, “System32” plus “ping.exe” with expected 124, and `.expect("mklink /J")`. See `timeout.rs:702–744,883–929`, `xargs/tests.rs:769,828,861` and `chmod.rs:830`. The Windows tools are unavailable. A native /bin/true child succeeds. Missing commands defensibly return 127 and the junction test fails in setup.

```sh
python3 "$D/repro.py" "$B" "$G" tools
```

**Failing tests**

```text
chmod::tests::junction_to_volume_root_is_refused
timeout::tests::child_output_goes_to_inherited_stdout
timeout::tests::command_completing_before_kill_after
timeout::tests::duration_grammar
timeout::tests::normal_and_child_status
timeout::tests::signal_grammar
timeout::tests::timeout_statuses
timeout::tests::verbose_and_foreground
xargs::tests::cmd_c_budget_counts_caret_escapes
xargs::tests::cmd_c_tail_caret_escapes_metacharacters
xargs::tests::windows_command_line_budget_splits_batches
```

### 28. Windows path identities

**TEST-ASSUMES-WINDOWS · 6 tests · 0% product confidence**

Examples include `is_native_root_operand(&ctx, r"C:\\", Path::new(r"C:\\"))`, “namespace root” for `T:\sandbox\root`, “it is dangerous to operate recursively on” for `Q:\`, “expected trailing backslash” and the expected `\\?\UNC\server\share` prefix. See `fsutil.rs:800,865,907`, `chmod.rs:756` and `cp/tests.rs:1189,1256`. Unix Path has no drive-prefix components and these backslash names are relative. Leaving such strings unchanged is defensible. The long native POSIX operand is assessed separately.

```sh
python3 "$D/repro.py" "$B" "$G" drive
```

**Failing tests**

```text
chmod::tests::native_root_floor_refusal
cp::tests::extended_path_preserves_trailing_separator
cp::tests::extended_path_preserves_unc_prefix
fsutil::tests::native_floor_predicate
fsutil::tests::preserve_root_operand_raw_and_native_roots
fsutil::tests::preserve_root_operand_shell_namespace
```

### 29. Missing link fixtures

**TEST-ASSUMES-WINDOWS · 5 tests · 0% product confidence**

In `du.rs:2468–2540` the #1670 cases guard the LX link or junction creation with `#[cfg(windows)]` and still expect success on “dirlink”. In `chmod.rs:868–884` only Windows creates lf, but the test requires “neither symbolic link 'dir/lf' nor referent has been changed”. Linux correctly cannot traverse an absent name or print a skip line for a nonexistent entry.

```sh
python3 "$D/repro.py" "$B" "$G" links
```

**Failing tests**

```text
chmod::tests::traversal_skips_symlinks_with_verbose_line
du::files0_from_tests::count_links_keeps_both_followed_dir_operands_1670
du::files0_from_tests::followed_junction_dir_operand_dedups_against_real_dir_1670
du::files0_from_tests::followed_lx_dir_operand_dedups_against_real_dir_1670
du::files0_from_tests::no_dereference_lx_link_and_dir_stay_distinct_1670
```

### 30. Backslash separators

**TEST-ASSUMES-WINDOWS · 3 tests · 0% product confidence**

The fixture creates b1/b2 but expects `rmdir -p 'b1\b2'` to succeed. GNU agrees that the literal backslash names a different path. The other assertions expect `updatedb: {native}\\nosuch` and `Walking {native}\\t...` in Rust strings (`updatedb.rs:642,664`). Linux uses forward slashes for native display.

```sh
python3 "$D/repro.py" "$B" "$G" sep
```

**Failing tests**

```text
rmdir::tests::parents_dot_prefix_and_backslash
updatedb::tests::missing_root_reports_reason_and_fails
updatedb::tests::verbose_wording_matches_the_predecessor
```

### 31. Sibling traversal order

**ENVIRONMENT · 1 test · 0% product confidence**

In `chmod.rs:425–444` the walk consumes read_dir in filesystem order. Both walks visit parents before children. The assertion at line 659 requires “sub/aa” before “sub/deep” as well. Creating deep then aa yields deep first on overlay and aa first on tmpfs. The paired runs and isolated reruns above show the effect with the binary unchanged.

```sh
python3 "$D/repro.py" "$B" "$G" order
```

**Failing tests**

```text
chmod::tests::recursive_preorder
```

### 32. Windows temporary base

**TEST-ASSUMES-WINDOWS · 1 test · 0% product confidence**

The test calls `.expect("tmp_base must answer")` at `mktemp.rs:628` before running mktemp. With empty MapEnv the only remaining fallback is GetTempPathW under cfg(windows) (`winux-core/src/path.rs:467–518`). Native Linux has /tmp directly and need not supply a remapped Windows base. The probe calls tmp_base with the same empty map.

```sh
python3 "$D/repro.py" "$B" "$G" tmp
```

**Failing tests**

```text
mktemp::tests::p_dir_bare_tmp_namespace_creates_via_tmp_base
```

## Count check

| Classification | Failures |
|---|---:|
| PRODUCT-DIVERGENCE | 15 |
| BACKEND-MISSING | 207 |
| ENVIRONMENT | 5 |
| TEST-ASSUMES-WINDOWS | 60 |
| UNKNOWN | 2 |
| **Total** | **289** |

**32 disjoint clusters = 15 + 207 + 5 + 60 + 2 = 289.** Subtract the one filesystem-order failure to recover 288. All 1,990 tests are accounted for on both filesystems.

The change is confined to `cloud-reports/c169-wx-linux-runtime-triage/` on `codex/c169-wx-linux-runtime-triage`. No product code or existing tests changed. No pull request was opened. I pushed the branch and verified the evidence commit `5ce6e8434acedd44948e63531fb5c7e79dad9529` against the remote. The final report commit follows it. Check the final remote tip against `git rev-parse HEAD` using `git ls-remote origin refs/heads/codex/c169-wx-linux-runtime-triage`.
