package starlark

import (
	"fmt"

	"go.starlark.net/syntax"
)

const sourceName = "<input>"

func Parse(src string) (*syntax.File, error) {
	file, err := (&syntax.FileOptions{}).Parse(sourceName, src, syntax.RetainComments)
	if err != nil {
		return nil, fmt.Errorf("parse starlark: %w", err)
	}
	return file, nil
}
