package main

import (
	"reflect"
	"testing"
)

func TestParseQueryOutputDeduplicatesAndSorts(t *testing.T) {
	output := "\n//b:test\n//a:binary\n//b:test\nwarning text\n"
	got := parseQueryOutput(output)
	want := []string{"//a:binary", "//b:test"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("parseQueryOutput() = %v, want %v", got, want)
	}
}

func TestUnexpectedTargetsReportsOnlyNewLinkTargets(t *testing.T) {
	allowed := []string{"//a:test", "//b:binary"}
	targets := []string{"//a:test", "//b:binary", "//c:test"}
	got := unexpectedTargets(targets, allowed)
	want := []string{"//c:test"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("unexpectedTargets() = %v, want %v", got, want)
	}
}

func TestUnexpectedTargetsAcceptsCurrentAllowlist(t *testing.T) {
	got := unexpectedTargets(allowedTargets, allowedTargets)
	if len(got) != 0 {
		t.Fatalf("unexpectedTargets() = %v, want none", got)
	}
}
