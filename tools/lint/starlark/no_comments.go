package main

import (
	"fmt"
	"io"
	"os"
	"strings"

	"go.starlark.net/syntax"

	starlark "harness/third_party/starlark-go"
)

const usage = `usage: no_comments <starlark-file>
       no_comments [--name <display>] <starlark-file>
       no_comments --log <path> --exit-code <path> [--name <display>] <starlark-file>
`

func main() { os.Exit(run(os.Args[1:], os.Stdout, os.Stderr)) }

type options struct {
	display  string
	file     string
	logPath  string
	exitPath string
}

// run returns 0 clean, 1 comments found, 2 error. In verdict-output mode the
// action always succeeds after writing the verdict files.
func run(args []string, stdout, stderr io.Writer) int {
	opts, ok := parseArgs(args)
	if !ok {
		fmt.Fprint(stderr, usage)
		return 2
	}
	code, message := check(opts.file, opts.display)
	if opts.logPath != "" {
		if err := writeVerdict(opts.logPath, opts.exitPath, code, message); err != nil {
			fmt.Fprintf(stderr, "no_comments: %v\n", err)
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
		return 2, fmt.Sprintf("no_comments: read %s: %v\n", file, err)
	}
	parsed, err := starlark.Parse(string(src))
	if err != nil {
		return 2, fmt.Sprintf("no_comments: %v\n", err)
	}
	c := firstComment(parsed)
	if c == nil {
		return 0, ""
	}
	return 1, fmt.Sprintf("%s:%d:%d: comments are not allowed\n", display, c.Start.Line, c.Start.Col)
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

// firstComment returns the earliest retained comment in the file, or nil.
// Comments may be attached to the file itself or to any syntax node. Walk
// calls its callback with a nil node after each node, so guard for that.
func firstComment(file *syntax.File) *syntax.Comment {
	first := earliest(nil, file.Comments())
	syntax.Walk(file, func(n syntax.Node) bool {
		if n == nil {
			return true
		}
		first = earliest(first, n.Comments())
		return true
	})
	return first
}

// earliest returns the comment with the smallest position among first and any
// comment attached to c.
func earliest(first *syntax.Comment, c *syntax.Comments) *syntax.Comment {
	if c == nil {
		return first
	}
	for _, group := range [][]syntax.Comment{c.Before, c.Suffix, c.After} {
		for i := range group {
			candidate := &group[i]
			if first == nil || before(candidate.Start, first.Start) {
				first = candidate
			}
		}
	}
	return first
}

func before(a, b syntax.Position) bool {
	if a.Line != b.Line {
		return a.Line < b.Line
	}
	return a.Col < b.Col
}
