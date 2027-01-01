// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
export module core:command_context;
import :opt;

export auto option_policy_for_command(std::string_view command)
    -> OptionParsePolicy {
  OptionParsePolicy policy;
  policy.allow_unknown_short_options_as_positionals =
      command == "printf" || command == "expr" || command == "test" ||
      command == "[" || command == "stty" || command == "kill" ||
      // #1488 rust2 wiring: util-linux rev owns -h/--help and -V/--version
      // that the registration metadata does not spell (`rev -h` prints the
      // util-linux help, rc 0 — rv14 gate row), so unknown short tokens
      // must reach the wired Rust body for its own getopt-shaped
      // diagnostics instead of aborting at the generic parser.
      command == "rev" ||
      // #1488 rust2 wiring: util-linux look registers -h/--help and
      // -V/--version in its own longopts table (`getopt_long(argc, argv,
      // "adft:Vh", ...)`), and the rust2 body answers both from
      // look.rs. Unknown short tokens must therefore reach the handler:
      // `look -h` prints the util-linux help and `look -V` the util-linux
      // version, both rc 0 (lk21/lk22 gate rows); letting the generic
      // parser abort would report "invalid option -- 'h'" instead.
      command == "look";
  if (command == "kill") {
    // [GNU] procps-ng kill (the differential oracle at /usr/bin/kill) parses
    // argv itself and answers an unknown option with its own
    // "kill: invalid argument X" + usage block; both unknown short and
    // unknown long tokens must reach the command body as operands for
    // that diagnostic (differential kill/12, `kill -p 424242`).
    policy.allow_unknown_long_options_as_positionals = true;
  }
  if (command == "uniq" || command == "diff" || command == "split") {
    // #1306: GNU getopt gives these commands' optional short options no
    // attached value inside a cluster: -D/-c/-d are flags there and the
    // rest of the cluster keeps parsing as further short options
    // (uniq -Dc, diff -cu, split -dl). Digits still reach the -NUM
    // rule (diff -c5, split -d5, uniq -D5), and --opt=value is
    // untouched. Commands that genuinely take a short attached value
    // (sed -i.bak, paste -d,) keep the default.
    policy.allow_optional_short_attached_values = false;
  }
  if (command == "env") {
    // #1303: GNU env scans options only up to the first non-option
    // token: an assignment or the command name ends option parsing, so
    // `env FOO=bar -i cmd` treats -i as the command and
    // `env echo --version` runs echo. Assignments are positionals to
    // the parser, so stopping after the first positional is exactly
    // this boundary (and it holds with or without POSIXLY_CORRECT).
    policy.stop_options_after_positionals = 1;
  }
  if (command == "timeout") {
    policy.stop_options_after_positionals = 2;
  }
  if (command == "getopt") {
    // [util-linux] getopt's own options end at the first operand
    // (the optstring); everything after it is data to normalize.
    policy.stop_options_after_positionals = 1;
  }
  if (command == "stdbuf" || command == "runcon" || command == "chroot") {
    // [GNU] The wrapper applets stop their own option parsing at the
    // first non-option operand: stdbuf at COMMAND, runcon at
    // CONTEXT (its command follows as the next operand), chroot at
    // NEWROOT. Everything from the wrapped command on passes through
    // untouched, so `stdbuf -oL ls -l`,
    // `runcon ctx ls -l` and `chroot /jail ls -l` run the wrapped
    // command instead of diagnosing its -l as their own option (#1375;
    // same discipline as nohup/xargs below). time joins the rust2
    // argv-ownership list below and no longer needs this pre-parse.
    policy.stop_options_after_positionals = 1;
  }
  if (command == "time") {
    // [GNU time] time owns its whole argument language: the wired rust2
    // body (rust2/crates/winux-cmds/src/time.rs, #1488) runs GNU time's
    // getopt_long run itself — the -o/-f formats with their missing-value
    // diagnostics, the -p/-v faces, and the wrapped command boundary the
    // old stop_options_after_positionals=1 pre-parse guarded (`time ls -l`
    // runs ls with its own -l, #1375). GNU time's own invalid-option and
    // cannot-run exits (125 family, tm04/tm12-tm15 gate rows) flow from
    // the body; the generic parser must not pre-empt them with the
    // coreutils wording (rc 1) and the branded -V interception must not
    // mask the body's version face.
    policy.all_args_are_positionals = true;
  }
  if (command == "stty") {
    // [GNU] stty owns its whole argument language: the wired rust2 body
    // (rust2/crates/winux-cmds/src/stty.rs) runs stty.c's getopt_long loop
    // itself - the option abbreviations, -F taking the token after it, the
    // settings after the options, and --help/--version answered wherever
    // they stand in argv (coreutils 9.4, probed: `stty --version --bogus`
    // and `stty --bogus --version` both print the version with rc 0, and
    // `stty --file --version` names --version as the device). The verb
    // owns the two options since #1985 item 9, and the generic parser used
    // to judge a later token first: `stty --version --bogus` answered
    // "unrecognized option" with rc 1 (#2202 review). Every token must
    // reach the body; this subsumes the short-option allowance above.
    policy.all_args_are_positionals = true;
  }
  if (command == "shred") {
    // The Rust handler consumes raw_args. Its getopt loop owns --help and
    // --version and stops at the first such option, even before bad flags.
    policy.all_args_are_positionals = true;
  }
  if (command == "patch" || command == "sort") {
    // [GNU] patch 2.7.6 and sort 9.4 own their whole argument languages:
    // the wired rust2 bodies (rust2/crates/winux-cmds/src/patch.rs and
    // sort.rs, #1488) run each upstream getopt_long table themselves and
    // answer the obsolescent spellings the 1.x registration tables never
    // declared — patch's -x debug, -B/-Y backup prefixes, -Z set-time and
    // the --merge conflict styles (pt07/pt09-pt13/pt25 gate rows), sort's
    // +POS/-POS and glued -yMEM obsolescent forms beside --debug
    // (so55/so74/so105 gate rows). The generic parser must not reject
    // those tokens ahead of the bodies with the coreutils "invalid
    // option" exit 2.
    policy.all_args_are_positionals = true;
  }
  if (command == "pgrep" || command == "pkill") {
    // [procps] pgrep/pkill own their argument language the way top does:
    // the wired rust2 bodies (rust2/crates/winux-cmds/src/pgrep.rs /
    // pkill.rs, #1488) reproduce procps' getopt_long run, and an unknown
    // option must reach the body for procps' own "unrecognized option"
    // diagnostic and exit 2 (pg16/pk13 gate rows) instead of the generic
    // parser's rc 1 wording.
    policy.all_args_are_positionals = true;
  }
  if (command == "chmod") {
    // [GNU] chmod owns its whole argument language: the wired rust2 body
    // (rust2/crates/winux-cmds/src/chmod.rs, #1488) runs coreutils chmod's
    // getopt_long table itself and parses the MODE grammar, including the
    // -X / +X execute-if-directory forms the generic parser rejects as
    // invalid options (cm54/cm60 gate rows; cm18/cm24 u+X already flow
    // through as operands). The C++ GNU negative-mode rewrite hook
    // (dispatcher.cppm) keeps running ahead of the body.
    policy.all_args_are_positionals = true;
  }
  if (command == "ls" || command == "dir" || command == "vdir") {
    // [GNU] The ls family owns its whole argument language: the wired
    // rust2 body (rust2/crates/winux-cmds/src/ls.rs, #1488; dir/vdir
    // forward through the same ls core) runs ls.c's getopt_long run
    // itself, including the --classify[=WHEN] argument grammar whose
    // invalid values GNU rejects with ls's own exit 1 diagnostic
    // (ls105 gate row). The generic parser must not judge --classify's
    // argument or any other token ahead of the body with its rc 2
    // usage path.
    policy.all_args_are_positionals = true;
  }
  if (command == "nohup") {
    // [GNU] coreutils nohup parses with a leading-'+' getopt: option
    // processing stops at the first non-option argument (the wrapped
    // command), so `nohup prog -flag` runs prog with -flag instead of
    // reporting -flag as an invalid nohup option.
    policy.stop_options_after_positionals = 1;
  }
  if (command == "env") {
    // [GNU] coreutils env also parses with a leading-'+' getopt: option
    // processing stops at the first non-option argument (an assignment
    // or the wrapped command's name), so `env ./ls -l` runs ls with its
    // own -l instead of reporting -l as an invalid env option, and a
    // leading-dash token after an assignment is the command to run
    // (#1353).
    policy.stop_options_after_positionals = 1;
  }
  if (command == "nice") {
    // [GNU] nice.c parses with a leading-'+' optstring ("+n:"): option
    // processing stops at the first non-option argument (the wrapped
    // command), so `nice -n 5 ls -l` runs ls with its own -l instead of
    // reporting -l as an invalid nice option (#1408).
    policy.stop_options_after_positionals = 1;
  }
  if (command == "xargs") {
    // [GNU findutils] xargs owns its whole argument language: its getopt_long
    // run (the -n/-s numeric grammar with GNU xstrtol saturation, -e eof,
    // -I replacestr, the wrapped utility and its argv) lives in the wired
    // rust2 body (rust2/crates/winux-cmds/src/xargs.rs, #1488), which also
    // stops option parsing at the utility name the way the old
    // stop_options_after_positionals=1 pre-parse did (`xargs cat -n` must
    // not report "option requires an argument", #1139) and saturates the
    // xstrtol spellings the generic parser rejects (`xargs -n +1` and the
    // 20-digit `-n` are valid GNU input, xa84/xa85 gate rows). The generic
    // parser must not consume or reject any token ahead of it.
    policy.all_args_are_positionals = true;
  }
  if (command == "watch") {
    // [GNU procps] watch.c parses with a leading-'+' optstring
    // ("+bCced::ghq:n:prtwvx"): option processing stops at the first
    // non-option argument (the watched command), so `watch ls -l`
    // passes -l to ls instead of reporting it as an invalid watch
    // option (#1127).
    policy.stop_options_after_positionals = 1;
  }
  if (command == "logger") {
    // [util-linux] logger owns its whole getopt_long run in the wired
    // rust2 body (rust2/crates/winux-cmds/src/logger.rs, #1960): the
    // optional-argument --id[=<id>] / --rfc5424[=<snip>] forms, -h/-V
    // inside clusters (`logger -sh` prints the usage, rc 0), option side
    // effects in argv order and the util-linux usage/version text. The
    // generic parser must not consume or reject any token ahead of it,
    // and the dispatcher's abbreviation/help/version pre-passes stand
    // down with the same flag (the sed/find treatment).
    policy.all_args_are_positionals = true;
  }
  // [GNU] printf.c and test.c never call getopt: "--help"/"--version" are
  // honored only as the sole argument (handled by the dispatcher), and
  // every other token is an operand.  Long-option tokens therefore stay
  // literal operands instead of producing "unrecognized option" errors,
  // and for printf everything after the format operand is data — a
  // trailing "-v", "-5" or "--help" is an argument, not an option.  The
  // WinuxCmd "-v" extension still parses ahead of the format.
  if (command == "printf") {
    policy.allow_long_options = false;
    policy.stop_options_after_positionals = 1;
  }
  if (command == "printenv") {
    // [GNU] printenv.c:99: the optstring is "+iu:0" — the leading
    // '+' stops option parsing at the first non-option argument,
    // so `printenv HOME -0` looks up a variable literally named
    // '-0' (and `--help` after an operand is a variable name too).
    policy.stop_options_after_positionals = 1;
  }
  // [util-linux] hexdump.c's getopt_long run ("bcCde:f:L::n:os:vxhV" plus
  // the long table: --canonical, --format, --color[=WHEN], ...) lives in
  // the wired rust2 body (hexdump.rs, #1988), which applies each option as
  // it is met and prints util-linux's own diagnostics, help (-h) and
  // version (-V). The generic parser passes every token through; the sole
  // --help/--version keep the branded interception (dispatcher.cppm).
  if (command == "hexdump") {
    policy.all_args_are_positionals = true;
  }
  // [vim] xxd.c's hand-rolled option scan ("-a -b -e -u -p -i -C -d -r -v"
  // flags plus the -c/-g/-o/-s/-l/-n valued options with strtol base-0
  // values, applied in argv order, first operand ends the scan) lives in
  // the wired rust2 body (xxd.rs, #1950), which prints vim xxd's own
  // diagnostics and -v version line and owns the exit faces (infile 2,
  // outfile 3, seek 4, backwards 5, cannot-revert 255). The 1.x option
  // table rejected -b/-e/-a/-d/-v ahead of the body, so the generic
  // parser passes every token through; the sole --help/--version keep the
  // branded interception (dispatcher.cppm).
  if (command == "xxd") {
    policy.all_args_are_positionals = true;
  }
  // [tree 2.1.1] tree.c never calls getopt: its hand-rolled loop takes the
  // value of -L/-P/-I/-o from the NEXT argument (even inside a cluster),
  // matches long options exactly or, for the valued ones, as a prefix
  // (--sort=size, --charset X) and answers anything else with its own
  // "Invalid argument" diagnostic plus the usage block. The wired rust2
  // body (rust2/crates/winux-cmds/src/tree.rs, #1952) owns that loop off
  // ctx.raw_args, so the generic parser and the help/version/abbreviation
  // pre-passes stand down (the sed/find treatment) — without this, the
  // generic parser judges --dirsfirst against the registration table and
  // exit-codes the product before the GNU-correct body ever runs.
  if (command == "tree" || command == "cpio") {
    policy.all_args_are_positionals = true;
  }
  if (command == "test" || command == "[") {
    policy.allow_long_options = false;
  }
  // [GNU] expr.c also parses no options with getopt: a leading "--foo" is an
  // expression token, so `expr --zzz` prints "--zzz" and exits 0 while
  // `expr 1 --help` is a syntax error.  Only the sole-argument spellings
  // reach the dispatcher's --help/--version interception (WinuxCmd #1215).
  if (command == "expr") {
    policy.allow_long_options = false;
  }
  // #1304: POSIXLY_CORRECT stops getopt permutation at the first
  // operand. glibc counts mere presence of the variable (unlike the
  // dispatcher's is_posixly_correct(), which also requires a non-empty
  // value). Commands whose argument grammar is not getopt-style keep
  // permuting: find parses an expression off the raw args, test/[ and
  // expr parse expressions, true/false never call getopt, and dd takes
  // KEY=VALUE operands plus a usage scan that ignores operand order.
  // (env needs no flag: its stop=1 above is the same boundary already.)
  if (command != "find" && command != "test" && command != "[" &&
      command != "expr" && command != "true" && command != "false" &&
      command != "dd") {
    policy.posixly_correct = std::getenv("POSIXLY_CORRECT") != nullptr;
  }
  // [GNU] fmt's obsolete "-WIDTH" width is argv[1]-only; digit options in
  // other positions get fmt.c's own diagnostic.
  policy.obsolete_numeric_width_hint = command == "fmt";
  if (command == "expand" || command == "unexpand") {
    // [GNU] coreutils 9.4: expand.c:48 optstring "it:0::1::...9::" gives
    // every digit an OPTIONAL argument and expand.c:204-215 passes
    // `optarg - 1` (digit + whole rest of the token) to parse_tab_stops
    // as one tab-list spec; unexpand.c:272 optstring ",0123456789at:"
    // accumulates digits and commas per character. The interior of a
    // digit-led token is therefore command-owned — `expand -4,8` converts
    // (WSL 9.4 probe) where a generic cluster scan would say
    // "invalid option -- ','" — so the token passes whole to the body.
    policy.digit_led_short_tokens_as_positionals = true;
  }
  // [GNU] sed.c owns its whole argument language: its getopt_long run
  // (option/operand permutation, -e/-f in-order compilation, -i[SUF]
  // expansion, --posix) lives in the wired rust2 body
  // (rust2/crates/winux-cmds/src/sed.rs, #1488), which also emits the GNU
  // getopt diagnostics and the full GNU usage block. The generic parser
  // must not consume or reject any token ahead of it (sed -e with no
  // argument, sed -l abc, unknown/ambiguous long options all reach the
  // library verbatim), and the dispatcher's abbreviation/help/version
  // pre-passes stand down with the same flag.
  if (command == "sed") {
    policy.all_args_are_positionals = true;
  }
  // [procps] top owns its whole argv language too: `-w[COLUMNS]` is an
  // optional ATTACHED value, `-o`/`--sort-override` take a `+`/`-` prefixed
  // field name, and `-O`/`-o` are case-sensitive neighbours. The wired rust2
  // body (rust2/crates/winux-cmds/src/top.rs, #1488 top lane) reproduces
  // procps' getopt_long run and its diagnostics, so no generic pre-pass may
  // consume or reject a token first. Scoped to this command only.
  if (command == "top") {
    policy.all_args_are_positionals = true;
  }
  // [GNU] pr.c owns its whole argument language too: the digit-accumulated
  // "-COLUMN" grammar (-3, -3 -2 => 32, -a3, -30) is not expressible with
  // the generic option table, and the wired rust2 body
  // (rust2/crates/winux-cmds/src/pr.rs, #1488 pr lane) reproduces pr.c's
  // getopt_long run — the old-option translation of -w/-s, the abbreviated
  // long options, the +FIRST[:LAST] operand form and the xstrtol
  // diagnostics. The generic parser must therefore not consume or reject any
  // token, and the abbreviation/help/version pre-passes stand down with it,
  // so `pr --hel` keeps getopt's own "ambiguous"-family error while
  // `pr --help` is the library's probed GNU text.
  if (command == "pr") {
    policy.all_args_are_positionals = true;
  }
  // [GNU] users owns its argv the same way #2030 argued for cmp: the wired
  // rust2 body (rust2/crates/winux-cmds/src/users.rs) is a getopt_long run
  // that reports an empty or ambiguous long name itself. The registration
  // table declares no real long option (only the virtual help/version), so
  // the generic pre-parse found no candidate for `--=v`, ended the parse
  // early, and answered the whole token with "unrecognized option '--=v'"
  // where GNU says "option '--=v' is ambiguous; possibilities: '--help'
  // '--version'". That is reachable on main, where users is already wired
  // (probed on the built 63329ffe product binary 2026-12-06), so this is an
  // Item200 product-path fix rather than a col-side one: with the flag the
  // token reaches the Rust body and the declared and undeclared table shapes
  // (col, users) agree.
  if (command == "users") {
    policy.all_args_are_positionals = true;
  }
  // [GNU] echo.c also never calls getopt (its hand-rolled scan consumes
  // only leading [-neE]-only tokens and treats everything else — "-0",
  // "-x", "--upper", "--repeat", a non-sole "--help" — as data). The
  // wired rust2 body
  // (echo.rs, #1488) owns that scan off ctx.raw_args, so the generic
  // parser stays permissive: unknown short tokens and every long token
  // pass through as operands and no echo argv is rejected here. The
  // declared -n/-e/-E (and the retired -u extension spelling) still
  // parse for option-occurrence bookkeeping only; the handler never reads
  // them. The retired -r/--repeat spelling is no longer registered
  // (#1621): as an INT_TYPE option it consumed and int-validated its
  // value ahead of the handler, rejecting non-integer/missing values
  // with rc 1; unregistered it passes through as data.
  if (command == "echo") {
    policy.allow_long_options = false;
    policy.allow_unknown_short_options_as_positionals = true;
  }
  // [GNU] coreutils truefalse.c never calls getopt: every operand is
  // ignored ("true -x -q --whatever" exits with the plain status and no
  // diagnostics), and --help/--version are honored only as the sole
  // argument — which the dispatcher intercepts before this parser runs.
  // Keep long-option parsing off so "--foo" stays an operand instead of
  // raising "unrecognized option", and let unknown short options pass as
  // operands too ("true -x" must exit 0, not 1, WinuxCmd #1196).
  if (command == "true" || command == "false") {
    policy.allow_long_options = false;
    policy.allow_unknown_short_options_as_positionals = true;
  }
  // [dos2unix 7.5.4] parse_options never calls getopt: it walks argv left
  // to right, matching whole spellings only (no abbreviations: `--verb` is
  // a wrong option that prints the usage), multi-letter single-dash
  // options (-iso, -1252, -ul, -ib...), files interleaved with options, and
  // its own -h/-V/-L texts (#1972). The wired rust2 body
  // (rust2/crates/winux-cmds/src/line_endings.rs) owns all of it for the
  // whole family, so the generic parser and the dispatcher's
  // abbreviation/help/version pre-passes stand down, as for sed.
  if (command == "dos2unix" || command == "unix2dos" || command == "d2u" ||
      command == "u2d") {
    policy.all_args_are_positionals = true;
  }
  // [GNU] find owns its whole argument language: every token after the
  // starting points is a predicate judged by find's own parser, and an
  // unknown one must be answered with find's "unknown predicate"
  // diagnostic, never by the generic option parser ("unrecognized
  // option '--zzz'" / "invalid option -- 'b'" for -bogus) or by operand
  // handling ("'-D': No such file or directory").  find has no long
  // options of its own (the only long name, --debug, is handled by
  // find's expression parser as the -D alias), and its single-dash
  // predicates are never clusters, so unknown dash tokens pass through
  // as positionals for find itself to judge (#1380).
  if (command == "find") {
    policy.allow_long_options = false;
    policy.allow_unknown_short_options_as_positionals = true;    // #1718: findutils parses its own argv in one left-to-right pass, so
    // an unknown predicate must be answered before a later malformed one.
    // Any generic option pass runs earlier and would pre-empt the
    // expression: `find . -foo -context` reported the ctx pre-parse's
    // "option requires an argument -- 'c'" instead of GNU's
    // "unknown predicate '-foo'", and `find . -name` the same getopt
    // error instead of "missing argument to '-name'". Handing every token
    // to find as an operand (the sed treatment) leaves the diagnostics to
    // the wired 4.9-compatible expression parser in
    // rust2/crates/winux-cmds/src/find/ (parse.rs handles -context by
    // reporting "invalid predicate -context: SELinux is not enabled.").
    policy.all_args_are_positionals = true;
  }
  // [procps-ng 4.0.4 / lsof 4.99.7] ps, vmstat and lsof own their whole
  // argument language in the wired rust2 bodies (WinuxCmd #1965, #1962,
  // #1966): ps mixes SysV, BSD ("aux", "f", a bare PID list) and GNU
  // options with its own two-pass parser; vmstat runs getopt_long with
  // procps diagnostics and usage on stderr; lsof has '+'-prefixed options
  // (+c, +d, +D, +L, +r) and options whose value is optional and pushed
  // back when it is not one (-F, -i, -o, -r). The generic parser must not
  // consume, reject or abbreviate any token ahead of them.
  if (command == "ps" || command == "vmstat" || command == "lsof") {
    policy.all_args_are_positionals = true;
  }
  // [GNU] man-db owns its whole argument language too: its getopt_long run
  // produces man's own wording ("unrecognized option '--x'" but the Try line
  // is "Try 'man --help' or 'man --usage' ...", not coreutils'), and the
  // rust2 body (rust2/crates/winux-cmds/src/man.rs, #1488) emits it. The
  // generic option pass would pre-empt it with the coreutils Try line, which
  // is exactly what the unit test caught on `man --bogus`. Handing every
  // token to man as an operand (the sed/find treatment) leaves the
  // diagnostics to the body.
  if (command == "man") {
    policy.all_args_are_positionals = true;
  }
  // less owns its whole argument language too (#1997 R3a/R3b): the rust2
  // body parses every token with its own getopt_long-shaped argopt table and
  // renders GNU less 710's help/version itself. The dispatcher already hands
  // --help/--version to the handler (own-help policy, the find precedent),
  // so the remaining job is to stop the C++ pre-parse from rejecting an
  // option the body accepts (`--help` is not a LESS_OPTIONS row: declaring
  // one would add a command.less.option.help catalog key with no distinct
  // meaning) or int-validating `-z`/`--line-num-width` before the body can
  // word its GNU diagnostic. Handing every token to the body as an operand
  // makes the rust2 argopt the single source of truth for less, exactly as
  // for find.
  if (command == "less") {
    policy.allow_long_options = false;
    policy.allow_unknown_short_options_as_positionals = true;
  }
  return policy;
}

export struct StringOptionOccurrence {
  std::string_view short_name;
  std::string_view long_name;
  std::string value;
  // [GNU] true when the occurrence carried an attached value
  // ("--opt=value", "--opt=", "-ovalue"); false for a bare OptionalString
  // occurrence, where GNU getopt reports optarg == nullptr (#1513).
  bool has_value = true;
};

export template <size_t N>
struct CommandContext {
  const std::array<cmd::meta::OptionMeta, N>* metas = nullptr;

  ParsedOptions<N> options;
  std::vector<std::string_view> raw_args;
  std::vector<std::string_view> positionals;
  std::string parse_error;

  template <typename T>
  T get(std::string_view name, T default_value) const {
    if (!metas) return default_value;

    for (size_t i = 0; i < N; ++i) {
      if ((*metas)[i].long_name == name || (*metas)[i].short_name == name) {
        return options.get<T>(i, default_value);
      }
    }
    return default_value;
  }

  bool has(std::string_view name) const {
    if (!metas) return false;

    for (size_t i = 0; i < N; ++i) {
      if ((*metas)[i].long_name == name || (*metas)[i].short_name == name) {
        return options.has(i);
      }
    }
    return false;
  }

  template <typename T>
  std::vector<T> get_all(std::string_view name) const {
    if (!metas) return {};

    for (size_t i = 0; i < N; ++i) {
      if ((*metas)[i].long_name == name || (*metas)[i].short_name == name) {
        return options.template get_all<T>(i);
      }
    }
    return {};
  }

  size_t count(std::initializer_list<std::string_view> names) const {
    if (!metas) return 0;

    size_t total = 0;
    for (const auto& occurrence : options.occurrences()) {
      if (occurrence.index >= N) continue;
      const auto& meta = (*metas)[occurrence.index];

      for (auto name : names) {
        if (meta.long_name == name || meta.short_name == name) {
          ++total;
          break;
        }
      }
    }
    return total;
  }

  std::vector<StringOptionOccurrence> string_occurrences(
      std::initializer_list<std::string_view> names) const {
    std::vector<StringOptionOccurrence> out;
    if (!metas) return out;

    for (const auto& occurrence : options.occurrences()) {
      if (occurrence.index >= N) continue;
      const auto& meta = (*metas)[occurrence.index];

      bool wanted = false;
      for (auto name : names) {
        if (meta.long_name == name || meta.short_name == name) {
          wanted = true;
          break;
        }
      }
      if (!wanted) continue;

      if (auto value = std::get_if<std::string>(&occurrence.value)) {
        out.push_back(StringOptionOccurrence{meta.short_name, meta.long_name,
                                             *value,
                                             occurrence.value_attached});
      }
    }
    return out;
  }
};

export template <size_t N>
CommandContext<N> make_context(
    std::span<std::string_view> args,
    const std::array<cmd::meta::OptionMeta, N>& metas, bool& ok,
    OptionParsePolicy policy) {
  auto parsed = parse_command(args, metas, policy);
  ok = parsed.ok;

  CommandContext<N> ctx;
  ctx.metas = &metas;
  ctx.options = std::move(parsed.options);
  ctx.raw_args.assign(args.begin(), args.end());
  ctx.positionals = std::move(parsed.positionals);
  ctx.parse_error = std::move(parsed.error_message);

  return ctx;
}

export template <size_t N>
CommandContext<N> make_context(
    std::span<std::string_view> args,
    const std::array<cmd::meta::OptionMeta, N>& metas, bool& ok) {
  return make_context(args, metas, ok, OptionParsePolicy{});
}
