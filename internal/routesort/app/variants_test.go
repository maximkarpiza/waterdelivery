package app

import "testing"

func TestSuggestQueryVariants(t *testing.T) {
	cases := []struct {
		in   string
		want []string
	}{
		{"Артема 112-59 код 20", []string{"Артема 112-59", "Артема 112", "Артема 112-59 код 20", "Артема 112 код 20"}},
		{"Щорса 110-206 Вниз Елки", []string{"Щорса 110-206", "Щорса 110", "Щорса 110-206 Вниз Елки", "Щорса 110 Вниз Елки"}},
		{"Вишневского роддом 22к", []string{"Вишневского роддом 22к", "Вишневского роддом"}},
		{"Мира", []string{"Мира"}},
	}
	for _, c := range cases {
		got := suggestQueryVariants(c.in)
		if len(got) != len(c.want) {
			t.Fatalf("%q: want %v, got %v", c.in, c.want, got)
		}
		for i := range c.want {
			if got[i] != c.want[i] {
				t.Fatalf("%q: variant %d: want %q, got %q", c.in, i, c.want[i], got[i])
			}
		}
	}
}
