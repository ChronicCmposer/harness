package main

import (
	"fmt"
	"io"
	"os"
	"strings"

	"go.starlark.net/syntax"

	starlark "harness/third_party/starlark-go"
)

const usage = `usage: no_sh <starlark-file>
       no_sh [--name <display>] <starlark-file>
       no_sh --log <path> --exit-code <path> [--name <display>] <starlark-file>
`

func main() { os.Exit(run(os.Args[1:], os.Stdout, os.Stderr)) }

type options struct {
	display  string
	file     string
	logPath  string
	exitPath string
}

// run returns 0 clean, 1 forbidden rule found, 2 error. In verdict-output mode
// the action always succeeds after writing the verdict files.
func run(args []string, stdout, stderr io.Writer) int {
	opts, ok := parseArgs(args)
	if !ok {
		fmt.Fprint(stderr, usage)
		return 2
	}
	code, message := check(opts.file, opts.display)
	if opts.logPath != "" {
		if err := writeVerdict(opts.logPath, opts.exitPath, code, message); err != nil {
			fmt.Fprintf(stderr, "no_sh: %v\n", err)
			return 2
		}
		return 0
	}
	if code == 0 {
		return 0
	}
	if code == 1 {
		fmt.Fprint(stdout, message)
		return 1
	}
	fmt.Fprint(stderr, message)
	return 2
}

// check returns the verdict code and its diagnostic message for a file.
func check(file, display string) (int, string) {
	src, err := os.ReadFile(file)
	if err != nil {
		return 2, fmt.Sprintf("no_sh: read %s: %v\n", file, err)
	}
	parsed, err := starlark.Parse(string(src))
	if err != nil {
		return 2, fmt.Sprintf("no_sh: %v\n", err)
	}
	rule, pos := firstForbiddenCall(parsed)
	if rule == "" {
		return 0, ""
	}
	return 1, fmt.Sprintf("%s:%d:%d: %s is not allowed\n", display, pos.Line, pos.Col, rule)
}

// writeVerdict writes the diagnostic and numeric verdict for one file.
func writeVerdict(logPath, exitPath string, code int, message string) error {
	if err := os.WriteFile(logPath, []byte(message), 0o644); err != nil {
		return fmt.Errorf("write %s: %w", logPath, err)
	}
	if err := os.WriteFile(exitPath, []byte(fmt.Sprintf("%d\n", code)), 0o644); err != nil {
		return fmt.Errorf("write %s: %w", exitPath, err)
	}
	return nil
}

// parseArgs accepts the legacy single-file form, the display-name form, and
// the verdict-output form. Unknown flags are usage errors.
func parseArgs(args []string) (options, bool) {
	opts := options{}
	var positional []string
	for i := 0; i < len(args); i++ {
		switch args[i] {
		case "--log":
			if i+1 >= len(args) || args[i+1] == "" {
				return options{}, false
			}
			opts.logPath = args[i+1]
			i++
		case "--exit-code":
			if i+1 >= len(args) || args[i+1] == "" {
				return options{}, false
			}
			opts.exitPath = args[i+1]
			i++
		case "--name":
			if i+1 >= len(args) {
				return options{}, false
			}
			opts.display = args[i+1]
			i++
		default:
			if strings.HasPrefix(args[i], "-") {
				return options{}, false
			}
			positional = append(positional, args[i])
		}
	}
	if len(positional) != 1 {
		return options{}, false
	}
	if (opts.logPath == "") != (opts.exitPath == "") {
		return options{}, false
	}
	opts.file = positional[0]
	if opts.display == "" {
		opts.display = opts.file
	}
	return opts, true
}

// firstForbiddenCall returns the earliest forbidden rule name and its source
// position, or an empty name when no call is forbidden.
func firstForbiddenCall(file *syntax.File) (string, syntax.Position) {
	firstRule := ""
	var firstPos syntax.Position
	syntax.Walk(file, func(n syntax.Node) bool {
		call, ok := n.(*syntax.CallExpr)
		if !ok {
			return true
		}
		rule, pos, ok := forbiddenCallee(call)
		if !ok {
			return true
		}
		if firstRule == "" || before(pos, firstPos) {
			firstRule = rule
			firstPos = pos
		}
		return true
	})
	return firstRule, firstPos
}

// forbiddenCallee reports whether a call targets a forbidden shell rule and
// where its name appears. It falls back to the call's opening parenthesis when
// the callee name has no valid position.
func forbiddenCallee(call *syntax.CallExpr) (string, syntax.Position, bool) {
	var name string
	var pos syntax.Position
	switch fn := call.Fn.(type) {
	case *syntax.Ident:
		name, pos = fn.Name, fn.NamePos
	case *syntax.DotExpr:
		if fn.Name == nil {
			return "", syntax.Position{}, false
		}
		name, pos = fn.Name.Name, fn.Name.NamePos
	default:
		return "", syntax.Position{}, false
	}
	if name != "sh_binary" && name != "sh_library" {
		return "", syntax.Position{}, false
	}
	if !pos.IsValid() {
		pos = call.Lparen
	}
	return name, pos, true
}

func before(a, b syntax.Position) bool {
	if a.Line != b.Line {
		return a.Line < b.Line
	}
	return a.Col < b.Col
}
