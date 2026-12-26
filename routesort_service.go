package main

import (
	"errors"

	rsmodels "waterdelivery/desktop/internal/routesort/models"
)

var errRouteSortUnavailable = errors.New("модуль сортировки маршрутов недоступен")

func (s *Service) Paste() string {
	if s.routeSort == nil {
		return ""
	}
	return s.routeSort.Paste()
}

func (s *Service) CopyText(text string) bool {
	if s.routeSort == nil {
		return false
	}
	return s.routeSort.CopyText(text)
}

func (s *Service) Preview(text string) rsmodels.PreviewResult {
	if s.routeSort == nil {
		return rsmodels.PreviewResult{}
	}
	return s.routeSort.Preview(text)
}

func (s *Service) ListSynonyms() ([]rsmodels.Synonym, error) {
	if s.routeSort == nil {
		return nil, errRouteSortUnavailable
	}
	return s.routeSort.ListSynonyms()
}

func (s *Service) SaveSynonym(original, corrected string) error {
	if s.routeSort == nil {
		return errRouteSortUnavailable
	}
	return s.routeSort.SaveSynonym(original, corrected)
}

func (s *Service) UpdateSynonym(original, corrected string) error {
	if s.routeSort == nil {
		return errRouteSortUnavailable
	}
	return s.routeSort.UpdateSynonym(original, corrected)
}

func (s *Service) DeleteSynonym(original string) error {
	if s.routeSort == nil {
		return errRouteSortUnavailable
	}
	return s.routeSort.DeleteSynonym(original)
}

func (s *Service) Suggest(text, city string) ([]rsmodels.Point, error) {
	if s.routeSort == nil {
		return nil, errRouteSortUnavailable
	}
	return s.routeSort.Suggest(text, city)
}

func (s *Service) SuggestFast(text, city string) ([]rsmodels.Point, error) {
	if s.routeSort == nil {
		return nil, errRouteSortUnavailable
	}
	return s.routeSort.SuggestFast(text, city)
}

func (s *Service) Sort(req rsmodels.SortRequest) rsmodels.SortResult {
	if s.routeSort == nil {
		return rsmodels.SortResult{Message: errRouteSortUnavailable.Error()}
	}
	return s.routeSort.Sort(req)
}

func (s *Service) PlanRun(req rsmodels.PlanRequest) rsmodels.PlanResult {
	if s.routeSort == nil {
		return rsmodels.PlanResult{Message: errRouteSortUnavailable.Error()}
	}
	return s.routeSort.PlanRun(req)
}

func (s *Service) ReorderRun(req rsmodels.ReorderRequest) rsmodels.PlanResult {
	if s.routeSort == nil {
		return rsmodels.PlanResult{Message: errRouteSortUnavailable.Error()}
	}
	return s.routeSort.ReorderRun(req)
}

func (s *Service) GetSettings() rsmodels.Settings {
	if s.routeSort == nil {
		return rsmodels.Settings{}
	}
	return s.routeSort.GetSettings()
}

func (s *Service) SaveSettings(st rsmodels.Settings) error {
	if s.routeSort == nil {
		return errRouteSortUnavailable
	}
	return s.routeSort.SaveSettings(st)
}
