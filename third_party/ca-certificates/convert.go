package main

import (
	"bufio"
	"bytes"
	"crypto/x509"
	"encoding/hex"
	"encoding/pem"
	"fmt"
	"os"
	"strings"
)

type certificate struct {
	label               string
	value               []byte
	issuer              []byte
	serial              []byte
	serverDistrustAfter bool
}

type trust struct {
	issuer          []byte
	serial          []byte
	serverAuth      string
	emailProtection string
}

type object struct {
	class string
	attrs map[string]string
	blobs map[string][]byte
}

func newObject(class string) *object {
	return &object{
		class: class,
		attrs: make(map[string]string),
		blobs: make(map[string][]byte),
	}
}

func parseCertdata(data []byte) ([]certificate, []trust, error) {
	scanner := bufio.NewScanner(bytes.NewReader(data))
	scanner.Buffer(make([]byte, 0, 64*1024), 8*1024*1024)

	var objects []*object
	var current *object
	inData := false

	for scanner.Scan() {
		line := scanner.Text()
		trimmed := strings.TrimSpace(line)

		if !inData {
			if trimmed == "BEGINDATA" {
				inData = true
			}
			continue
		}
		if trimmed == "" || strings.HasPrefix(trimmed, "#") {
			continue
		}

		fields := strings.Fields(trimmed)
		if len(fields) == 0 || !strings.HasPrefix(fields[0], "CKA_") {
			continue
		}

		name := fields[0]
		if name == "CKA_CLASS" {
			if current != nil {
				objects = append(objects, current)
			}
			class := ""
			if len(fields) >= 3 {
				class = fields[2]
			}
			current = newObject(class)
			continue
		}

		if current == nil {
			return nil, nil, fmt.Errorf("certdata.txt: attribute %q appears before CKA_CLASS", name)
		}

		if len(fields) >= 2 && fields[1] == "MULTILINE_OCTAL" {
			blob, err := readOctalBlock(scanner, name)
			if err != nil {
				return nil, nil, err
			}
			current.blobs[name] = blob
			continue
		}

		if len(fields) >= 3 {
			current.attrs[name] = fields[2]
		}
	}
	if current != nil {
		objects = append(objects, current)
	}
	if err := scanner.Err(); err != nil {
		return nil, nil, fmt.Errorf("certdata.txt: read: %w", err)
	}
	if !inData {
		return nil, nil, fmt.Errorf("certdata.txt: missing BEGINDATA marker")
	}

	return splitObjects(objects)
}

func readOctalBlock(scanner *bufio.Scanner, name string) ([]byte, error) {
	var encoded strings.Builder
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "END" {
			return decodeOctal(encoded.String()), nil
		}
		encoded.WriteString(line)
	}
	return nil, fmt.Errorf("certdata.txt: unterminated MULTILINE_OCTAL for %q", name)
}

func decodeOctal(s string) []byte {
	out := make([]byte, 0, len(s)/4)
	for i := 0; i < len(s); i++ {
		if s[i] != '\\' {
			continue
		}
		value, digits := 0, 0
		for j := i + 1; j < len(s) && digits < 3; j++ {
			if s[j] < '0' || s[j] > '7' {
				break
			}
			value = value*8 + int(s[j]-'0')
			digits++
		}
		if digits == 0 {
			continue
		}
		out = append(out, byte(value))
		i += digits
	}
	return out
}

func splitObjects(objects []*object) ([]certificate, []trust, error) {
	var certs []certificate
	var trusts []trust

	for _, obj := range objects {
		switch obj.class {
		case "CKO_CERTIFICATE":
			certs = append(certs, certificate{
				label:               unquote(obj.attrs["CKA_LABEL"]),
				value:               obj.blobs["CKA_VALUE"],
				issuer:              obj.blobs["CKA_ISSUER"],
				serial:              obj.blobs["CKA_SERIAL_NUMBER"],
				serverDistrustAfter: len(obj.blobs["CKA_NSS_SERVER_DISTRUST_AFTER"]) > 0,
			})
		case "CKO_NSS_TRUST":
			trusts = append(trusts, trust{
				issuer:          obj.blobs["CKA_ISSUER"],
				serial:          obj.blobs["CKA_SERIAL_NUMBER"],
				serverAuth:      obj.attrs["CKA_TRUST_SERVER_AUTH"],
				emailProtection: obj.attrs["CKA_TRUST_EMAIL_PROTECTION"],
			})
		}
	}
	return certs, trusts, nil
}

func unquote(value string) string {
	if len(value) >= 2 && value[0] == '"' && value[len(value)-1] == '"' {
		return value[1 : len(value)-1]
	}
	return value
}

func trustKey(issuer, serial []byte) string {
	return hex.EncodeToString(issuer) + "\x00" + hex.EncodeToString(serial)
}

func permitsServerAuth(cert certificate, tr trust, hasTrust bool) bool {
	if !hasTrust {
		return false
	}
	if cert.serverDistrustAfter {
		return false
	}
	return tr.serverAuth == "CKT_NSS_TRUSTED_DELEGATOR"
}

func Convert(data []byte) ([]byte, error) {
	certs, trusts, err := parseCertdata(data)
	if err != nil {
		return nil, err
	}

	trustsByKey := make(map[string]trust, len(trusts))
	for _, tr := range trusts {
		trustsByKey[trustKey(tr.issuer, tr.serial)] = tr
	}

	var bundle bytes.Buffer
	included := 0
	for _, cert := range certs {
		tr, hasTrust := trustsByKey[trustKey(cert.issuer, cert.serial)]
		if !permitsServerAuth(cert, tr, hasTrust) {
			continue
		}
		if len(cert.value) == 0 {
			return nil, fmt.Errorf("certdata.txt: certificate %q has no CKA_VALUE", cert.label)
		}
		parsed, err := x509.ParseCertificate(cert.value)
		if err != nil {
			return nil, fmt.Errorf("certdata.txt: certificate %q: %w", cert.label, err)
		}
		if !parsed.IsCA {
			continue
		}
		if err := pem.Encode(&bundle, &pem.Block{Type: "CERTIFICATE", Bytes: cert.value}); err != nil {
			return nil, fmt.Errorf("encode certificate %q: %w", cert.label, err)
		}
		included++
	}
	if included == 0 {
		return nil, fmt.Errorf("certdata.txt: no server-auth CA certificates found")
	}
	return bundle.Bytes(), nil
}

func main() {
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: convert <certdata.txt> <ca-certificates.crt>")
		os.Exit(2)
	}

	inputPath, outputPath := os.Args[1], os.Args[2]
	data, err := os.ReadFile(inputPath)
	if err != nil {
		fail(err)
	}
	bundle, err := Convert(data)
	if err != nil {
		fail(err)
	}
	if err := os.WriteFile(outputPath, bundle, 0o644); err != nil {
		fail(err)
	}
}

func fail(err error) {
	fmt.Fprintf(os.Stderr, "ca-certificates convert: %v\n", err)
	os.Exit(1)
}
