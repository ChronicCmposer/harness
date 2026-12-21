package main

import (
	"strings"
	"testing"
)

func TestConvertContextPatch(t *testing.T) {
	input := `BASH PATCH REPORT
=================

Patch-ID: bash53-001

*** ../bash-5.3/jobs.c	Fri Mar  7 18:48:44 2025
--- jobs.c	Mon Jul 14 10:25:13 2025
***************
*** 1,5 ****
  a
! b
  c
- removed
  d
--- 1,4 ----
  a
! B
  c
  d
`
	want := `--- a/jobs.c
+++ b/jobs.c
@@ -1,5 +1,4 @@
 a
-b
+B
 c
-removed
 d
`
	got, err := convertContextPatch(input)
	if err != nil {
		t.Fatalf("convertContextPatch returned error: %v", err)
	}
	if got != want {
		t.Fatalf("unexpected output:\n--- got ---\n%s--- want ---\n%s", got, want)
	}
}

func TestConvertInsertionAndDeletion(t *testing.T) {
	input := `*** ../bash-5.3/subst.c	date
--- subst.c	date
***************
*** 10,11 ****
--- 10,13 ----
  x
+ new1
+ new2
  y
*** ../bash-5.3/jobs.c	date
--- jobs.c	date
***************
*** 4,7 ****
  a
- b
- c
  d
--- 4,5 ----
`
	want := `--- a/subst.c
+++ b/subst.c
@@ -10,2 +10,4 @@
 x
+new1
+new2
 y

--- a/jobs.c
+++ b/jobs.c
@@ -4,4 +4,2 @@
 a
-b
-c
 d
`
	got, err := convertContextPatch(input)
	if err != nil {
		t.Fatalf("convertContextPatch returned error: %v", err)
	}
	if got != want {
		t.Fatalf("unexpected output:\n--- got ---\n%s--- want ---\n%s", got, want)
	}
}

func TestRejectsInvalidContextDiff(t *testing.T) {
	cases := []struct {
		name    string
		input   string
		wantErr string
	}{
		{
			name: "path mismatch",
			input: `*** ../bash-5.3/a.c	x
--- b.c	y
***************
*** 1,1 ****
  a
--- 1,1 ----
  a
`,
			wantErr: "disagree",
		},
		{
			name: "count mismatch",
			input: `*** ../bash-5.3/a.c	x
--- a.c	y
***************
*** 1,3 ****
  a
--- 1,1 ----
  a
`,
			wantErr: "does not match",
		},
		{
			name: "unexpected prefix",
			input: `*** ../bash-5.3/a.c	x
--- a.c	y
***************
*** 1,1 ****
  a
--- 1,1 ----
? a
`,
			wantErr: "unexpected line prefix",
		},
		{
			name:    "empty input",
			input:   "not a patch\n",
			wantErr: "no context-diff file sections",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			_, err := convertContextPatch(tc.input)
			if err == nil {
				t.Fatal("expected an error")
			}
			if !strings.Contains(err.Error(), tc.wantErr) {
				t.Fatalf("error %q does not contain %q", err, tc.wantErr)
			}
		})
	}
}
