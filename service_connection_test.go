package main

import "testing"

func TestAlternateAmveraURL(t *testing.T) {
	cases := []struct {
		in   string
		want string
	}{
		{
			in:   "postgresql://wd_client:pass@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.dev:5432/waterdelivery?sslmode=prefer",
			want: "postgresql://wd_client:pass@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.tech:5432/waterdelivery?sslmode=prefer",
		},
		{
			in:   "postgresql://wd_client:pass@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.tech:5432/waterdelivery?sslmode=prefer",
			want: "postgresql://wd_client:pass@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.dev:5432/waterdelivery?sslmode=prefer",
		},
		{
			in:   "postgresql://user:pass@db.example.com:5432/waterdelivery",
			want: "",
		},
		{
			in:   "not-a-url",
			want: "",
		},
	}
	for _, tc := range cases {
		if got := alternateAmveraURL(tc.in); got != tc.want {
			t.Fatalf("alternateAmveraURL(%q) = %q, want %q", tc.in, got, tc.want)
		}
	}
}

func TestCandidateURLs(t *testing.T) {
	dev := "postgresql://wd_client:pass@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.dev:5432/waterdelivery?sslmode=prefer"
	s := &Service{cfg: Config{DbURL: dev}}
	got := s.candidateURLsLocked()
	if len(got) != 2 {
		t.Fatalf("candidateURLsLocked() len = %d, want 2", len(got))
	}
	if got[0] != dev {
		t.Fatalf("candidateURLsLocked()[0] = %q, want %q", got[0], dev)
	}
	wantAlt := "postgresql://wd_client:pass@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.tech:5432/waterdelivery?sslmode=prefer"
	if got[1] != wantAlt {
		t.Fatalf("candidateURLsLocked()[1] = %q, want %q", got[1], wantAlt)
	}
}
