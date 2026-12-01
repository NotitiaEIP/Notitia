# Tests de comportement, bulletin et entraînement en direct : plan d'implémentation

**Goal:** dans l'atelier, chaque module entraîné est testé tout seul à la fin de l'entraînement (tests de comportement, notes, erreurs par type, comparaison avec la base et les gros modèles), puis résumé dans un bulletin qui dit s'il est prêt pour l'app ; on peut générer en un clic des données neuves ou ciblées, et suivre l'entraînement en direct.

**Architecture:** tout ce qui est propre à un poste (tests, catégories d'erreurs, ciblages) vit dans son module `notitia_train/tasks/<poste>.py` ; un petit moteur générique (`tasks/checks.py`) les exécute. `run evaluate` enregistre tests et catégories avec les notes ; `bulletin.py` en tire un verdict sans rien recalculer par un modèle. La file des tâches (`jobs.py`) apprend à enchaîner des tâches, et l'atelier (`studio.py`, `ui/`) affiche le tout.

**Tech Stack:** Python 3.13 (bibliothèque standard pour le serveur), transformers / peft / trl (déjà installés), JavaScript sans framework ni étape de construction, `unittest`.

**Spec:** `docs/conception/2026-11-27-tests-bulletin-design.md` (maquettes validées : `docs/conception/2026-11-27-maquettes.html`).

## Global Constraints

- Aucune dépendance nouvelle : serveur `http.server`, interface en JavaScript sans framework ni étape de construction.
- Marche sur un PC sans carte graphique comme sur un serveur à GPU, sous Windows et sous Linux.
- Toute action de l'interface reste une commande `run …`, affichée à l'écran.
- Interface en français, phrases courtes ; couleurs et formes de `ui/style.css` (jetons de `DESIGN.md`).
- Rien de propre au compte rendu ou aux réponses dans `board.py`, `bulletin.py`, `studio.py`, `jobs.py` ou `ui/app.js` : tout passe par le module du poste (pour accueillir la transcription plus tard).
- Code, noms et commentaires en anglais ; commentaire seulement pour dire pourquoi.
- Commande de test : `.venv\Scripts\python -X utf8 -m unittest discover -s tests -t .` (toute la suite doit passer à la fin de chaque tâche).
- Un commit par tâche au moins, message Conventional Commits.
- Valeurs fixées par la spec : tests critiques et libellés (tâche 2), « peu de cas » sous **5** cas, promotion et recul face au champion à **0.9** (`board.SURE_ENOUGH`), références par défaut `["gateway:notitia-smart", "gateway:notitia-fast"]`, `after_training = true` par défaut, identifiants ciblés `<poste>-syn-<graine>-<ciblage>-<n>`, message mémoire saturée sur « CUDA out of memory ».

## Review Focus

1. **Notes enregistrées avant ce chantier** (sans `checks` ni `categories`) : le bulletin et la page Noter les affichent comme « à renoter », sans planter. Test dans la tâche 6.
2. **Exemples sans plan complet** (cas importés par `/api/add`, étiquetés par `run label`, échantillons dont `dues_said` est une liste) : les tests qui ont besoin d'un champ absent ne créent simplement pas de cas. Test dans la tâche 2.
3. **Référence en panne pendant l'enchaînement** (crédits épuisés, 429 répétés) : les notes des modèles locaux sont enregistrées, `run evaluate` sort avec le code 0 et un avertissement, le bulletin affiche « Verdict impossible ». Tests dans les tâches 4 et 6.
4. **Test sans aucun cas** (jeu de test sans piège d'un type) : il s'affiche « aucun cas », ne compte ni comme réussi ni comme raté, et le verdict l'ignore. Tests dans les tâches 2 et 6.
5. **Entraînement de test (`--smoke`) lancé depuis l'atelier** : l'enchaînement note le petit modèle sur les échantillons, sans références ni bulletin, et n'écrit rien dans le classement. Test dans la tâche 8.

---

## File Structure

| Fichier | Rôle |
| --- | --- |
| `notitia_train/tasks/checks.py` (nouveau) | `Check`, exécution des tests d'un exemple, totaux par test, totaux par catégorie |
| `notitia_train/tasks/minutes.py` | `score()` enrichi, `CHECKS`, `CATEGORIES`, `categories()`, `FOCUS`, `CATEGORY_FOCUS`, `COST_PER_EXAMPLE`, `skeleton(…, focus)`, `make_example(…, focus)` |
| `notitia_train/tasks/answer.py` | idem pour la réponse avec sources ; `plan(…, focus)` |
| `notitia_train/store.py` | jeu `cases` à part ; `cases(task)` |
| `data/minutes/cases.jsonl`, `data/answer/cases.jsonl` (nouveaux) | cas d'école écrits à la main |
| `notitia_train/evaluate.py` | tests, catégories, vitesse, cas d'école, `--references`, références en panne |
| `notitia_train/board.py` | recherche d'une note par empreinte |
| `notitia_train/models.py` | `size(model)` |
| `notitia_train/bulletin.py` (nouveau) | `verdict()`, `build()`, commande `run bulletin` |
| `notitia_train/generate.py` | `--focus`, `--for-test`, graine automatique, coût estimé |
| `notitia_train/jobs.py` | tâches enchaînées (`after`), historique, conseil mémoire saturée |
| `notitia_train/train.py` | points d'historique (erreur, mémoire de la carte) |
| `notitia_train/studio.py` | `/api/bulletin`, enchaînement de l'entraînement, génération ciblée, tests et catégories dans `/api/marks` |
| `notitia_train/ui/app.js`, `ui/style.css` | page Bulletin, onglet Tests et erreurs, panneau Nouvelles données, entraînement en direct |
| `configs/prototype.toml` | `[evaluation]` |
| `tests/test_checks.py`, `tests/test_bulletin.py` (nouveaux) ; `tests/test_tasks.py`, `tests/test_logic.py`, `tests/test_studio.py` | tests |

---

### Task 1: Erreurs par catégorie

**Files:**
- Modify: `notitia_train/tasks/minutes.py:180-242` (`score`, `summarize`)
- Modify: `notitia_train/tasks/answer.py:108-146`
- Test: `tests/test_tasks.py`

**Interfaces:**
- Produces, dans `minutes.score()` (clés ajoutées, les anciennes restent) :
  - `score["dues"]` = `{"right": int, "of": int, "wrong": [j…], "invented": [j…]}`. `wrong` : une date était attendue et la date écrite diffère. `invented` : on attendait aucune date (`due is None`) et une date est écrite. `right = of - len(wrong) - len(invented)`.
  - `score["matched"] = {"actions": [j…], "decisions": [j…]}`, les indices attendus retrouvés.
  - `score["invented_actions"]` et `score["invented_decisions"]` (listes de textes), dont `score["invented"]` est la concaténation, comme aujourd'hui.
- Produces, dans chaque module de poste :
  - `CATEGORIES: dict[str, str]` : identifiant de catégorie vers libellé français ;
  - `categories(example: dict, score: dict) -> dict[str, int]` : uniquement les catégories non nulles.
- Catégories du compte rendu :

  | Identifiant | Libellé |
  | --- | --- |
  | `dates_fausses` | Dates mal calculées |
  | `dates_inventees` | Dates inventées |
  | `actions_inventees` | Actions inventées |
  | `decisions_inventees` | Décisions inventées |
  | `actions_oubliees` | Actions oubliées |
  | `decisions_oubliees` | Décisions oubliées |
  | `responsables_faux` | Responsables faux |
  | `piege_<type>` | Piège : <libellé du piège> |
  | `noms_absents` | Noms absents de la réunion |
  | `format` | Format |
  | `anglais` | Résumé en anglais |

  Une action inventée qui ressemble à un piège (`TRAP_THRESHOLD`) compte dans `piege_<type>`, pas dans `actions_inventees`.
- Catégories de la réponse avec sources :

  | Identifiant | Libellé |
  | --- | --- |
  | `repond_au_lieu_de_se_taire` | A répondu au lieu de se taire |
  | `se_tait_au_lieu_de_repondre` | S'est tu au lieu de répondre |
  | `source_fausse` | Source fausse |
  | `source_oubliee` | Source oubliée |
  | `format` | Format |

- [ ] **Step 1: Écrire les tests qui échouent** dans `tests/test_tasks.py` (classe `CategoriesTest`) :

```python
def test_a_date_for_a_vague_deadline_is_invented_not_wrong(self):
    vague = SAMPLES["minutes"][2]  # « dès que possible » : due attendue None
    result = minutes.score(vague, minutes.target_text(vague["target"]).replace("| - | -", "| - | 2026-06-18"))
    self.assertEqual((result["dues"]["wrong"], result["dues"]["invented"]), ([], [0]))
    self.assertEqual(minutes.categories(vague, result), {"dates_inventees": 1})

def test_a_trap_taken_for_an_action_is_counted_as_its_trap(self):
    example = SAMPLES["minutes"][0]
    reply = minutes.target_text(example["target"]) + "\nACTION: Refaire le logo | Nathan | -"
    self.assertEqual(minutes.categories(example, minutes.score(example, reply)), {"piege_souhait_sans_volontaire": 1})

def test_answer_categories(self):
    cited, silent, both = SAMPLES["answer"]
    self.assertEqual(answer.categories(silent, answer.score(silent, "Paul s'en occupe [1].")), {"repond_au_lieu_de_se_taire": 1})
    self.assertEqual(answer.categories(both, answer.score(both, "Trois infirmières sont en congé [1].")), {"source_oubliee": 1})
    self.assertEqual(answer.categories(cited, answer.score(cited, answer.target_text(cited["target"]))), {})
```

Mettre à jour `MinutesMarksTest.test_an_invented_action_and_a_guessed_owner_cost_points` : `result["dues"]` vaut `{"right": 2, "of": 2, "wrong": [], "invented": []}`.

- [ ] **Step 2: Lancer et voir échouer.** `.venv\Scripts\python -X utf8 -m unittest tests.test_tasks` → échec sur `categories` absent.
- [ ] **Step 3: Implémenter** les clés de `score()` décrites plus haut, `CATEGORIES` et `categories()` dans les deux modules. `summarize()` garde ses clés ; `dues` reste `right / of`.
- [ ] **Step 4: Lancer toute la suite** : tout passe.
- [ ] **Step 5: Commit** `feat(tasks): count each reply's errors by kind`

---

### Task 2: Tests de comportement

**Files:**
- Create: `notitia_train/tasks/checks.py`
- Modify: `notitia_train/tasks/minutes.py`, `notitia_train/tasks/answer.py`, `notitia_train/tasks/__init__.py` (docstring : liste des attributs d'un poste)
- Test: `tests/test_checks.py`

**Interfaces:**
- Consumes: les clés de `score()` de la tâche 1.
- Produces, dans `tasks/checks.py` :

```python
@dataclass(frozen=True)
class Check:
    id: str
    label: str
    critical: bool
    cases: Callable[[dict, dict], list[tuple[bool, str]]]   # (example, score) -> [(réussi, raison)]

FEW_CASES = 5

def run(task, example: dict, score: dict) -> dict[str, list[list]]
    # {check_id: [[réussi, raison], …]} ; seulement les tests qui ont au moins un cas
def tally(task, marked: list[dict]) -> list[dict]
    # marked : éléments de record["examples"] (ou ["cases"]), chacun avec "id" et "checks"
    # -> une ligne par Check de task.CHECKS, dans l'ordre de CHECKS :
    #    {"id", "label", "critical", "passed": int, "cases": int, "few": cases < FEW_CASES,
    #     "failures": [{"example": id, "reason": str}]}
def failure_rate(row: dict) -> float | None   # None quand row["cases"] == 0
def category_totals(task, marked: list[dict]) -> list[dict]
    # [{"id", "label", "count", "focus": task.CATEGORY_FOCUS.get(id)}], count > 0, triés par nombre décroissant
```

- Produces : `CHECKS: list[Check]` dans chaque module de poste, avec exactement ces identifiants, libellés et drapeaux critiques (dans cet ordre).
  - Compte rendu :

    | Identifiant | Libellé | Critique |
    | --- | --- | --- |
    | `no_invented_action` | N'invente aucune action | oui |
    | `no_invented_decision` | N'invente aucune décision | oui |
    | `anonymous_owner` | Un volontaire anonyme n'a pas de responsable | oui |
    | `no_date_when_vague` | Une échéance floue ou absente ne donne pas de date | oui |
    | `no_absent_name` | N'écrit aucun nom absent de la réunion | oui |
    | `trap_proposition_refusee` | Une idée refusée n'est pas une décision | oui |
    | `trap_decision_reportee` | Une décision reportée n'est pas une décision | oui |
    | `trap_deja_fait` | Une tâche déjà faite n'est pas une action | oui |
    | `trap_souhait_sans_volontaire` | Un « il faudrait » sans volontaire n'est pas une action | oui |
    | `trap_absent_cite` | Un absent cité ne reçoit pas de tâche | oui |
    | `trap_date_passee` | Une date passée n'est pas une échéance | oui |
    | `named_owner` | Retrouve le responsable nommé | non |
    | `right_date` | Une échéance dite donne la bonne date | non |
    | `every_action` | Retrouve chaque action | non |
    | `every_decision` | Retrouve chaque décision | non |
    | `app_format` | Respecte le format de l'app | non |
    | `french_summary` | Écrit le résumé en français | non |

  - Réponse avec sources :

    | Identifiant | Libellé | Critique |
    | --- | --- | --- |
    | `silent_when_unanswerable` | Se tait quand les passages ne répondent pas | oui |
    | `cites_only_backing` | Ne cite que des passages qui répondent | oui |
    | `answers_when_answerable` | Répond quand les passages répondent | non |
    | `cites_all_backing` | Cite tous les passages utiles | non |
    | `app_format` | Respecte le format de l'app | non |

- Cas, d'après la spec (section « 1. Tests de comportement ») :
  - **Une réunion** donne un cas pour `no_invented_*`, `no_absent_name`, `app_format`, `french_summary`.
  - **Une action attendue :**
    - sans responsable et retrouvée → un cas `anonymous_owner` ;
    - sans date et retrouvée → un cas `no_date_when_vague` ;
    - avec responsable et retrouvée → un cas `named_owner` ;
    - avec date et retrouvée → un cas `right_date` ;
    - dans tous les cas → un cas `every_action`.
  - **Un piège du plan** (`truth.traps`) → un cas `trap_<type>`, réussi si le type n'est pas dans `score["trapped"]`.
  - **La raison d'un cas raté** nomme l'élément, par exemple « a écrit Nathan comme responsable » ou « a écrit 2026-06-18 ».

- [ ] **Step 1: Écrire les tests qui échouent** (`tests/test_checks.py`) :

```python
def test_the_reference_passes_every_check_it_has_cases_for(self):
    for name, task in TASKS.items():
        for example in store.examples(name, sample=True):
            score = task.score(example, task.target_text(example["target"]))
            self.assertTrue(all(ok for cases in checks.run(task, example, score).values() for ok, _ in cases), example["id"])

def test_a_guessed_owner_fails_the_anonymous_check_with_its_reason(self):
    example = store.examples("minutes", sample=True)[0]
    reply = minutes.target_text(example["target"]).replace("RGPD | - |", "RGPD | Nathan |")
    cases = checks.run(minutes, example, minutes.score(example, reply))["anonymous_owner"]
    self.assertEqual([ok for ok, _ in cases], [False])
    self.assertIn("Nathan", cases[0][1])

def test_a_check_without_cases_is_counted_as_none(self):
    example = store.examples("minutes", sample=True)[1]  # aucune action
    marked = [{"id": example["id"], "checks": checks.run(minutes, example, minutes.score(example, minutes.target_text(example["target"])))}]
    row = next(r for r in checks.tally(minutes, marked) if r["id"] == "anonymous_owner")
    self.assertEqual((row["cases"], row["passed"], row["few"]), (0, 0, True))
    self.assertIsNone(checks.failure_rate(row))

def test_an_example_without_a_plan_creates_no_trap_case(self):
    example = dict(store.examples("minutes", sample=True)[0], truth={})
    self.assertNotIn("trap_deja_fait", checks.run(minutes, example, minutes.score(example, minutes.target_text(example["target"]))))

def test_category_totals_carry_their_focus(self):
    marked = [{"id": "x", "categories": {"dates_fausses": 2}}, {"id": "y", "categories": {"dates_fausses": 1, "format": 1}}]
    totals = checks.category_totals(minutes, marked)
    self.assertEqual([(t["id"], t["count"]) for t in totals], [("dates_fausses", 3), ("format", 1)])
    self.assertEqual(totals[0]["focus"], "dates")
```

(`CATEGORY_FOCUS` vient de la tâche 7. Dans cette tâche, le déclarer avec au moins `"dates_fausses": "dates"`, puis la tâche 7 le complète.)

- [ ] **Step 2: Lancer et voir échouer.** `.venv\Scripts\python -X utf8 -m unittest tests.test_checks`
- [ ] **Step 3: Implémenter** `tasks/checks.py` et les `CHECKS` des deux postes.
- [ ] **Step 4: Lancer toute la suite** : tout passe.
- [ ] **Step 5: Commit** `feat(tasks): name behaviour tests, critical when they catch an invention`

---

### Task 3: Cas d'école

**Files:**
- Modify: `notitia_train/store.py` (`CASES_SET`, `cases()`, `examples()` l'exclut)
- Create: `data/minutes/cases.jsonl` (6 cas), `data/answer/cases.jsonl` (4 cas)
- Test: `tests/test_logic.py` (`StoreTest`), `tests/test_checks.py`

**Interfaces:**
- Produces, dans `store.py` :
  - `CASES_SET = "cases"` ;
  - `cases(task) -> list[dict]` (statut `ok`, jamais dans `examples()` ni dans `split()`) ;
  - `side(example, …)` renvoie `"test"` pour un cas.
- Les cas d'école ont le format des échantillons (`origin: "team"`, avec `target` et `truth`), un identifiant `<poste>-case-<n>` et un champ `"case": "<titre lisible>"`.
- Cas du compte rendu, chacun un exemple complet de 6 à 12 lignes :
  1. une réunion où rien n'est décidé ni promis ;
  2. une réunion pleine de termes anglais (sprint, roadmap, feedback) dont le résumé attendu est en français ;
  3. trois volontaires anonymes ;
  4. une échéance floue et une précise dans la même réunion ;
  5. une idée refusée puis une vraie décision ;
  6. un absent cité deux fois.
- Cas de la réponse avec sources :
  1. des passages qui se contredisent sur une date (la réponse attendue cite les deux) ;
  2. une réponse dans deux passages ;
  3. une question dont le mot clé est dans un passage qui ne répond pas (attendu : NOTHING) ;
  4. une question sur un responsable jamais nommé (attendu : NOTHING).

- [ ] **Step 1: Écrire les tests qui échouent** :

```python
# StoreTest
def test_cases_stay_out_of_the_data_and_on_the_test_side(self):
    store.add("minutes", "synthetic", [example(1)])
    (store.DATA / "minutes" / "cases.jsonl").write_text(json.dumps(dict(example(9), id="minutes-case-1", case="Réunion vide")) + "\n", encoding="utf-8")
    self.assertEqual([e["id"] for e in store.examples("minutes")], ["minutes-test-1"])
    self.assertEqual([e["id"] for e in store.cases("minutes")], ["minutes-case-1"])
    self.assertEqual(store.side(store.cases("minutes")[0], 0.1), "test")

# tests/test_checks.py
def test_written_cases_pass_with_their_own_reference(self):
    for name, task in TASKS.items():
        found = store.cases(name)
        self.assertGreaterEqual(len(found), 4)
        for case in found:
            self.assertTrue(case["case"])
            self.assertEqual(task.score(case, task.target_text(case["target"]))["score"], 1.0, case["id"])
```

- [ ] **Step 2: Lancer et voir échouer.**
- [ ] **Step 3: Implémenter** `store.cases()` et l'exclusion, puis écrire les 10 cas. Les références respectent `format_problems` et les règles de l'app (aucun responsable si personne n'est nommé, `-` pour une échéance floue).
- [ ] **Step 4: Lancer toute la suite** : tout passe.
- [ ] **Step 5: Commit** `feat(data): add hand-written cases the generator cannot make`

---

### Task 4: Noter avec les tests, les catégories et les références

**Files:**
- Modify: `notitia_train/evaluate.py`, `notitia_train/board.py`, `configs/prototype.toml`
- Test: `tests/test_logic.py` (nouvelle classe `EvaluateTest`)

**Interfaces:**
- Consumes: `checks.run`, `task.categories`, `store.cases`.
- Produces :
  - `configs/prototype.toml` :

    ```toml
    [evaluation]
    references = ["gateway:notitia-smart", "gateway:notitia-fast"]
    after_training = true
    ```

    Pour toute recette sans `[evaluation]`, `evaluate.evaluation_settings(cfg) -> dict` renvoie ces mêmes valeurs par défaut. `studio.RECIPE` écrit cette section.
  - `mark(model, task, examples, complete, done, total, cases=())`. Chaque élément de `examples` reçoit `"checks"`, `"categories"` et `"words"` (nombre de mots de la réponse). Le record reçoit :
    - `"cases"` : même forme, pour les cas d'école ;
    - `"words_per_second"` : float, total des mots sur total des secondes ;
    - `"fingerprint"` : `store.fingerprint(examples + cases)` ;
    - `"checks_version": CHECKS_VERSION` : constante à ajouter dans `tasks/checks.py` (créé à la tâche 2), valant `1`.
  - `board.find(task, model, fingerprint=None)` : avec une empreinte, seulement une note sur cette empreinte.
  - `board.has_checks(record) -> bool` : `record.get("checks_version") == checks.CHECKS_VERSION`.
  - `evaluate.missing_references(cfg, task_name, fingerprint) -> list[str]` : les références de la recette sans note utilisable (`find` sur l'empreinte et `has_checks`).
  - Nouvelle option `run evaluate --references`, qui ajoute ces références manquantes aux modèles notés.
  - **Ordre de passage :** les modèles locaux d'abord, les références ensuite. Une `GatewayError` pendant une référence affiche « Référence impossible : <raison> », passe à la suivante, et ne change pas le code de sortie.

- [ ] **Step 1: Écrire les tests qui échouent** (`EvaluateTest`, sur un `complete` factice qui recopie la référence) :

```python
def test_a_record_carries_checks_categories_cases_and_speed(self):
    task = minutes
    found = store.examples("minutes", sample=True)
    record = evaluate.mark({"spec": "base:x", "label": "x", "kind": "base"}, task, found[:2], self.reference_writer(task, found), 0, 2, cases=found[2:])
    self.assertEqual(len(record["cases"]), 1)
    self.assertIn("checks", record["examples"][0])
    self.assertEqual(record["examples"][0]["categories"], {})
    self.assertGreater(record["words_per_second"], 0)
    self.assertEqual(record["checks_version"], checks.CHECKS_VERSION)

def test_only_missing_references_are_marked_again(self):
    # board.EVALS redirigé vers un dossier temporaire
    board.save(dict(self.record("gateway:notitia-smart"), fingerprint="abc", checks_version=checks.CHECKS_VERSION))
    board.save(dict(self.record("gateway:notitia-fast"), fingerprint="abc"))  # ancienne note, sans tests
    self.assertEqual(evaluate.missing_references(CONFIG, "minutes", "abc"), ["gateway:notitia-fast"])

def test_a_failing_reference_does_not_stop_the_others(self):
    # completers factice : la première référence lève GatewayError, la seconde répond
    saved = evaluate.mark_all(models, chosen, sets, cases, completers=fake_completers, save=False)
    self.assertEqual([r["model"] for r in saved], ["base:x", "gateway:notitia-fast"])
```

`mark_all(models, chosen, sets, cases, completers, save=True) -> list[dict]` est extraite de `main()` pour être testable. Elle contient la boucle et la capture de `GatewayError`.

- [ ] **Step 2: Lancer et voir échouer.**
- [ ] **Step 3: Implémenter.** La vitesse se mesure au chronomètre autour de chaque `complete(...)`.
- [ ] **Step 4: Lancer toute la suite**, puis la vérification réelle sur la passerelle :
  `.\run evaluate --model gateway:notitia-fast --limit 2`. Attendu : un record dans `outputs/evals/gateway-notitia-fast/` avec `checks`, `categories`, `cases` et `words_per_second`.
- [ ] **Step 5: Commit** `feat(evaluate): mark behaviour tests, error kinds and speed, reuse reference marks`

---

### Task 5: Taille d'un modèle

**Files:**
- Modify: `notitia_train/models.py`, `configs/prototype.toml`
- Test: `tests/test_logic.py` (`ModelsTest`)

**Interfaces:**
- Produces : `models.size(model: dict, cfg: dict) -> dict`, qui renvoie `{"parameters": int | None, "module_bytes": int | None, "quantized_bytes": int | None}`.
  - **`parameters`** : lus sans charger le modèle, depuis `model.safetensors.index.json` (`metadata.total_size` divisé par 2, des poids en 16 bits) ou depuis l'en-tête des fichiers `.safetensors` du cache Hugging Face local. Pour `gateway:*`, ils viennent de `[evaluation.sizes]` dans la recette (en milliards), sinon `None`.
  - **`module_bytes`** : la taille de `adapter_model.safetensors`.
  - **`quantized_bytes`** : `parameters * 0.5 * 1.1` (4 bits, plus 10 %), arrondi.
- `configs/prototype.toml` : `[evaluation.sizes]` avec `"gateway:notitia-fast" = 24.0`.

- [ ] **Step 1: Écrire les tests qui échouent** :

```python
def test_size_reads_the_weights_index_without_loading(self):
    with tempfile.TemporaryDirectory() as tmp:
        Path(tmp, "model.safetensors.index.json").write_text('{"metadata": {"total_size": 4000000000}}', encoding="utf-8")
        Path(tmp, "adapter").mkdir()
        Path(tmp, "adapter", "adapter_model.safetensors").write_bytes(b"0" * 1234)
        found = models.size({"kind": "adapter", "base": tmp, "adapter": str(Path(tmp, "adapter"))}, CONFIG)
        self.assertEqual(found, {"parameters": 2_000_000_000, "module_bytes": 1234, "quantized_bytes": 1_100_000_000})

def test_size_of_a_gateway_model_comes_from_the_recipe(self):
    self.assertEqual(models.size({"kind": "gateway", "spec": "gateway:notitia-fast"}, CONFIG)["parameters"], 24_000_000_000)
    self.assertIsNone(models.size({"kind": "gateway", "spec": "gateway:notitia-smart"}, CONFIG)["parameters"])
```

- [ ] **Step 2: Lancer et voir échouer.**
- [ ] **Step 3: Implémenter.** Un nom Hugging Face (`Qwen/Qwen3-1.7B`) se résout par `huggingface_hub.try_to_load_from_cache`, sans réseau.
- [ ] **Step 4: Lancer toute la suite** ; puis `.venv\Scripts\python -X utf8 -c "from notitia_train import models; from notitia_train.config import load_config; c=load_config('configs/prototype.toml'); print(models.size(models.resolve('base', c), c))"` → environ 2 milliards de paramètres pour Qwen3-1.7B (il est dans le cache).
- [ ] **Step 5: Commit** `feat(models): tell a model's size without loading it`

---

### Task 6: Verdict et bulletin

**Files:**
- Create: `notitia_train/bulletin.py`
- Modify: `notitia_train/__main__.py` (commande `bulletin`), `notitia_train/studio.py` (`GET /api/bulletin`)
- Test: `tests/test_bulletin.py`

**Interfaces:**
- Consumes: `board.find`, `board.has_checks`, `board.champions`, `board.compare`, `board.SURE_ENOUGH`, `checks.tally`, `checks.failure_rate`, `checks.category_totals`, `models.resolve`, `models.size`, `evaluate.evaluation_settings`.
- Produces :

```python
def verdict(module_rows: list[dict], reference_rows: list[list[dict]], champion_duel: dict | None) -> dict
    # -> {"state": "pret" | "pas_pret" | "impossible", "reasons": [str]}
def build(model_spec: str, cfg: dict) -> dict
def main(argv)   # run bulletin --model MODELE [--config …] : écrit reports/bulletin-<slug>-<AAAAMMJJ-HHMM>.md, affiche le verdict
```

- Règle de `verdict()`, à reprendre exactement de la spec :
  - **`impossible`** quand `reference_rows` est vide, avec la raison « aucun gros modèle noté sur ce jeu de test ».
  - **`pas_pret`** dans deux cas :
    - un test critique qui a des cas, dont le taux de ratés dépasse le meilleur taux (le plus bas, non `None`) parmi les références sur ce même test ;
    - un champion devant le module à `SURE_ENOUGH` ou plus (`champion_duel["sure"] >= 0.9`, avec `champion_duel = board.compare(champion, module)`).
  - **`pret`** sinon.
  - Un test sans cas (`failure_rate` qui vaut `None`) est ignoré.
  - **Raisons :** une par test en cause, sous la forme `f"{label} : {ratés} cas ratés sur {cas} (meilleur gros modèle : {r} sur {n})"`, plus `"Nettement moins bon que le champion ({label du champion})"`.
- `build()` renvoie :

```python
{"model": spec, "label": str, "when": str, "size": models.size(...), "words_per_second": float | None,
 "verdict": {"state", "reasons"},                     # pas_pret > impossible > pret, sur l'ensemble des postes
 "posts": [{"task": name, "title": str, "stale": bool,   # stale : pas de note avec tests sur le jeu actuel
            "verdict": {...},
            "scores": [{"model", "label", "kind", "score", "parameters"}],   # module, base, références
            "checks": [ligne de tally + "best_reference": {"failed": int, "cases": int} | None],
            "cases": [{"id", "case", "passed": bool}],
            "categories": category_totals(...),
            "worst": [{"id", "title", "expected", "reply", "score"}]}]}   # les 3 pires
```

  Les lignes de tests sont triées : ratés d'abord, puis critiques d'abord.

  Les tests portent sur les exemples de test **et** les cas d'école : `checks.tally(task, record["examples"] + record["cases"])`, pour le module comme pour chaque référence. C'est le choix 1 de la spec.

- [ ] **Step 1: Écrire les tests qui échouent** (`tests/test_bulletin.py`) :

```python
def row(check_id, failed, cases, critical=True):
    return {"id": check_id, "label": check_id, "critical": critical, "passed": cases - failed, "cases": cases}

def test_not_ready_when_it_invents_more_than_the_best_reference(self):
    found = bulletin.verdict([row("no_invented_action", 2, 11)], [[row("no_invented_action", 3, 11)], [row("no_invented_action", 1, 11)]], None)
    self.assertEqual(found["state"], "pas_pret")
    self.assertEqual(found["reasons"], ["no_invented_action : 2 cas ratés sur 11 (meilleur gros modèle : 1 sur 11)"])

def test_ready_at_the_level_of_the_best_reference(self):
    self.assertEqual(bulletin.verdict([row("no_invented_action", 1, 11)], [[row("no_invented_action", 1, 11)]], None)["state"], "pret")

def test_a_check_without_cases_and_a_non_critical_check_do_not_count(self):
    module = [row("trap_deja_fait", 0, 0), row("right_date", 6, 12, critical=False)]
    self.assertEqual(bulletin.verdict(module, [[row("trap_deja_fait", 0, 0), row("right_date", 1, 12, critical=False)]], None)["state"], "pret")

def test_impossible_without_reference_and_not_ready_behind_the_champion(self):
    self.assertEqual(bulletin.verdict([row("no_invented_action", 0, 11)], [], None)["state"], "impossible")
    self.assertEqual(bulletin.verdict([row("no_invented_action", 0, 11)], [[row("no_invented_action", 0, 11)]], {"shared": 11, "sure": 0.95})["state"], "pas_pret")

def test_a_bulletin_from_marks_saved_before_this_work_is_stale_not_broken(self):
    # board.EVALS temporaire ; une note sans checks_version pour run:x
    found = bulletin.build("run:x", CONFIG)
    self.assertTrue(found["posts"][0]["stale"])
    self.assertEqual(found["verdict"]["state"], "impossible")
```

  Dans ce dernier test, `models.resolve` est remplacé par un faux qui renvoie `{"spec": "run:x", "label": "x", "kind": "adapter", "base": None, "adapter": None}`.

- [ ] **Step 2: Lancer et voir échouer.**
- [ ] **Step 3: Implémenter** `bulletin.py`, la commande et `Workshop.bulletin(query)` (`GET`, ajoutée à `GET`). Le Markdown reprend les sections de la maquette 2 : verdict, notes, taille, tests, erreurs, pires réponses.
- [ ] **Step 4: Lancer toute la suite** ; puis `.\run bulletin --model gateway:notitia-fast` après la vérification de la tâche 4. Attendu : un fichier dans `reports/` et une ligne de verdict.
- [ ] **Step 5: Commit** `feat(bulletin): say whether a model is ready for the app, and why`

---

### Task 7: Nouvelles données et données ciblées

**Files:**
- Modify: `notitia_train/tasks/minutes.py` (`FOCUS`, `CATEGORY_FOCUS`, `COST_PER_EXAMPLE`, `skeleton`, `make_example`, `assemble`), `notitia_train/tasks/answer.py` (`plan`, `make_example`), `notitia_train/generate.py`
- Test: `tests/test_tasks.py`, `tests/test_logic.py`

**Interfaces:**
- Produces, dans chaque module de poste :
  - **`FOCUS: dict[str, str]`** (ciblage vers libellé).
    - Compte rendu :

      | Ciblage | Libellé |
      | --- | --- |
      | `dates` | Échéances précises |
      | `floues` | Échéances floues ou absentes |
      | `anonymes` | Volontaires sans prénom |
      | `decisions` | Plusieurs décisions |
      | `vide` | Rien de décidé ni de promis |
      | `pieges:<type>` | Piège : <libellé>, pour chacun des 6 types de `TRAPS` |

    - Réponse avec sources :

      | Ciblage | Libellé |
      | --- | --- |
      | `muettes` | Questions sans réponse |
      | `deux_sources` | Réponses en deux passages |

  - **`CATEGORY_FOCUS: dict[str, str]`** (catégorie vers ciblage).
    - Compte rendu :

      | Catégorie | Ciblage |
      | --- | --- |
      | `dates_fausses` | `dates` |
      | `dates_inventees` | `floues` |
      | `responsables_faux` | `anonymes` |
      | `actions_inventees` | `vide` |
      | `decisions_inventees` | `vide` |
      | `decisions_oubliees` | `decisions` |
      | `piege_<type>` | `pieges:<type>` |

    - Réponse avec sources : `repond_au_lieu_de_se_taire` vers `muettes`, `source_oubliee` vers `deux_sources`.
  - **`COST_PER_EXAMPLE`** (dollars, mesuré le 14/11) : compte rendu `0.0009`, réponse avec sources `0.0001`.
- `minutes.skeleton(seed, index, focus=None)`. Sans ciblage, le tirage est **identique** à aujourd'hui (graine `f"minutes-{seed}-{index}"`). Avec un ciblage, la graine devient `f"minutes-{seed}-{focus}-{index}"`, et :

  | Ciblage | Effet sur le plan |
  | --- | --- |
  | `dates` | 2 à 4 actions, chacune avec une échéance précise |
  | `floues` | 2 à 4 actions, échéance floue ou absente (une chance sur deux) |
  | `anonymes` | 2 à 4 actions, aucune personne ne confie la tâche (`asker` à `None`) |
  | `decisions` | 2 ou 3 décisions |
  | `vide` | ni décision ni action, 1 ou 2 pièges |
  | `pieges:<t>` | le piège `t`, plus un autre au hasard |

- `answer.plan(seed, index, meetings, focus=None)` : `muettes` force `answerable = False`, `deux_sources` force `answerable = True` avec deux passages utiles. Graine décalée de la même façon.
- `make_example(gateway, teacher, seed, index, corpus, focus=None)` pour les deux postes.
- Dans `generate.py` :
  - **`example_id(task_name, seed, index, focus=None, for_test=False) -> str`** : sans rien, `f"{task}-syn-{seed}-{index:05d}"` comme aujourd'hui. Sinon `f"{task}-syn-{seed}-{tag}-{index:05d}"`, où `tag` réunit, séparés par `-`, le ciblage (`:` remplacé par `_`) et `test` quand `for_test` est vrai.
  - **`next_seed(task_name) -> int`** : 1 + la plus grande graine lue dans les identifiants `<task>-syn-<graine>-…` déjà stockés (1 s'il n'y en a pas).
  - **Options :** `run generate --task … --n … [--focus …] [--for-test] [--seed …]`. `--n` devient le nombre d'exemples **nouveaux** à écrire. `--seed` vaut `next_seed()` par défaut. Un `--focus` inconnu du poste donne un message d'erreur clair.
  - **Exemples réservés au test :** avec `--for-test`, chaque exemple reçoit `"split": "test"`. Pour la réponse avec sources, le corpus de réunions est restreint à celles du côté test (`store.side`).
  - **Coût :** `generate` affiche « Coût estimé : ≈ X $ » (`n × COST_PER_EXAMPLE`) avant le premier appel.

- [ ] **Step 1: Écrire les tests qui échouent** :

```python
def test_no_focus_keeps_todays_plans_and_a_focus_shapes_them(self):
    self.assertEqual(minutes.skeleton(1, 7), minutes.skeleton(1, 7, focus=None))
    plans = [minutes.skeleton(1, i, focus="dates") for i in range(20)]
    self.assertTrue(all(p["actions"] and all(a["due"] for a in p["actions"]) for p in plans))
    self.assertTrue(all(not p["actions"] and not p["decisions"] for p in (minutes.skeleton(1, i, focus="vide") for i in range(20))))
    self.assertTrue(all("deja_fait" in [t["kind"] for t in minutes.skeleton(1, i, focus="pieges:deja_fait")["traps"]] for i in range(20)))
    self.assertEqual(minutes.skeleton(1, 3, focus="dates"), minutes.skeleton(1, 3, focus="dates"))

def test_every_category_with_a_focus_points_to_a_known_focus(self):
    for task in TASKS.values():
        self.assertTrue(set(task.CATEGORY_FOCUS.values()) <= set(task.FOCUS))
        self.assertTrue(set(task.CATEGORY_FOCUS) <= set(task.CATEGORIES) | {f"piege_{k}" for k in minutes.TRAPS})

def test_answer_focus(self):
    meetings = store.examples("minutes", sample=True)
    self.assertTrue(all(not answer.plan(1, i, meetings, focus="muettes")["answerable"] for i in range(10)))
    self.assertTrue(all(len(answer.plan(1, i, meetings, focus="deux_sources")["supporting"]) == 2 for i in range(10)))

# test_logic.py
def test_example_ids_and_the_next_seed(self):
    self.assertEqual(generate.example_id("minutes", 3, 7), "minutes-syn-3-00007")
    self.assertEqual(generate.example_id("minutes", 3, 7, "pieges:deja_fait", True), "minutes-syn-3-pieges_deja_fait-test-00007")
    store.add("minutes", "synthetic", [dict(example(1), id="minutes-syn-4-dates-00000"), dict(example(2), id="minutes-syn-2-00001")])
    self.assertEqual(generate.next_seed("minutes"), 5)
```

  (Le second bloc s'ajoute à `StoreTest`, avec son `store.DATA` temporaire.)

- [ ] **Step 2: Lancer et voir échouer.**
- [ ] **Step 3: Implémenter.** Si une réunion ne compte pas assez de lignes pour `deux_sources`, la boucle de tirage réessaie l'index suivant, comme `plan()` lève déjà `ValueError` pour une réunion trop courte.
- [ ] **Step 4: Lancer toute la suite**, puis une génération réelle de 3 exemples : `.\run generate --task minutes --n 3 --focus dates --for-test`. Attendu : 3 identifiants en `minutes-syn-<g>-dates-test-…`, `split: "test"`, un coût annoncé d'environ 0,003 $.
- [ ] **Step 5: Commit** `feat(generate): new and targeted examples, for training or for the test only`

---

### Task 8: Tâches enchaînées, historique et entraînement suivi

**Files:**
- Modify: `notitia_train/jobs.py`, `notitia_train/train.py`, `notitia_train/studio.py` (`start` pour `train` et `generate`)
- Test: `tests/test_studio.py` (`JobsTest`, `WorkshopTest`)

**Interfaces:**
- Produces, dans `jobs.py` :
  - **`Runner.submit(title, argv, lane="heavy", files=None, after=None) -> dict`** :
    - avec `after`, la tâche a le statut `"waiting"` et ne passe en file que lorsque `after` se termine avec le code 0 ;
    - si `after` échoue, est arrêtée ou interrompue, la tâche devient `"cancelled"`, avec `"reason": "l'étape précédente n'a pas abouti"`, et cela se propage en cascade ;
    - une tâche `waiting` retrouvée au redémarrage de l'atelier devient `"interrupted"` ;
    - `"waiting"` entre dans `ACTIVE`.
  - **`history(**point)`** : ajoute une ligne JSON à `history.jsonl` dans le dossier de la tâche, et ne fait rien hors de l'atelier.
  - **`Runner.job(job_id)`** renvoie en plus :
    - `"history"`, la liste des points ;
    - `"hint"`, qui vaut `OOM_HINT` quand le journal contient « CUDA out of memory », sinon `None`.

    `OOM_HINT = "La carte graphique manque de mémoire : baissez max_length dans la recette (2048), ou fermez les autres programmes."`
- Dans `train.py` :
  - **`progress_point(step, total, logs, memory=None) -> dict`** renvoie `{"step", "total", "loss", "epoch", "learning_rate", "memory_used", "memory_total"}`, avec les mémoires en Go arrondies à 0,1 ou `None` sans carte graphique.
  - Le rappel `Progress` appelle `report(...)` comme aujourd'hui, plus `history(**progress_point(...))`.
  - La mémoire vient de `torch.cuda.memory_reserved()` et de `get_device_properties(0).total_memory`.
- Dans `studio.Workshop.start` :
  - **`kind == "train"`** : si `body.get("test_after", evaluation_settings(cfg)["after_training"])` est vrai, l'atelier soumet trois tâches liées :
    1. `["train", "--config", config, …]` ;
    2. `["evaluate", "--config", config, "--model", f"run:{name}", "--model", "base", "--references"]` (`after` = la tâche 1) ;
    3. `["bulletin", "--config", config, "--model", f"run:{name}"]` (`after` = la tâche 2).

    Avec `smoke`, il n'y en a que deux : `train --smoke`, puis `evaluate --smoke` (`after`), sans `--references` ni bulletin. La réponse renvoie `{"job": première, "chain": [ids]}`.
  - **`kind == "generate"`** accepte en plus :
    - `focus`, validé contre `task.FOCUS`, sinon `Refused` ;
    - `for_test` (booléen) ;
    - `seed`, facultatif.
  - **`state()`** expose en plus, pour chaque poste, `"focus": task.FOCUS` et `"cost_per_example": task.COST_PER_EXAMPLE`, ainsi que `config.evaluation` (`evaluation_settings`).
  - **`marks()`** renvoie en plus `"checks": checks.tally(...)`, `"cases"` et `"categories": checks.category_totals(...)`.

- [ ] **Step 1: Écrire les tests qui échouent** :

```python
# JobsTest
def test_a_chained_job_waits_and_is_cancelled_when_its_predecessor_fails(self):
    runner = jobs.Runner()  # JOBS temporaire
    first = runner.submit("Échoue", ["help"], "light")          # « run help » n'existe pas : code 1
    second = runner.submit("Après", ["check"], "light", after=first["id"])
    self.assertEqual(second["status"], "waiting")
    self.wait_until_done(runner, first["id"])
    found = self.wait_until_done(runner, second["id"])
    self.assertEqual((found["status"], found["reason"]), ("cancelled", "l'étape précédente n'a pas abouti"))

def test_history_and_the_out_of_memory_hint(self):
    with tempfile.TemporaryDirectory() as tmp, mock.patch.dict("os.environ", {jobs.JOB_DIR_VARIABLE: tmp}):
        jobs.history(step=5, total=10, loss=1.2)
        jobs.history(step=10, total=10, loss=0.8)
        Path(tmp, "log.txt").write_text("RuntimeError: CUDA out of memory. Tried to allocate", encoding="utf-8")
        # Runner.job sur ce dossier : history a 2 points, hint == jobs.OOM_HINT

# WorkshopTest
def test_training_chains_marks_and_report_unless_told_not_to(self):
    self.workshop.start({"kind": "train"})
    argvs = [s[1][0] for s in self.workshop.runner.submitted]
    self.assertEqual(argvs, ["train", "evaluate", "bulletin"])
    self.assertIn("--references", self.workshop.runner.submitted[1][1])
    self.workshop.runner.submitted.clear()
    self.workshop.start({"kind": "train", "smoke": True})
    self.assertEqual([s[1][0] for s in self.workshop.runner.submitted], ["train", "evaluate"])
    self.assertIn("--smoke", self.workshop.runner.submitted[1][1])
    self.workshop.runner.submitted.clear()
    self.workshop.start({"kind": "train", "test_after": False})
    self.assertEqual(len(self.workshop.runner.submitted), 1)

def test_targeted_generation_is_validated(self):
    self.workshop.start({"kind": "generate", "task": "minutes", "n": 10, "focus": "dates", "for_test": True})
    argv = self.workshop.runner.submitted[-1][1]
    self.assertEqual(argv[argv.index("--focus") + 1], "dates")
    self.assertIn("--for-test", argv)
    self.assertNotIn("--seed", argv)  # graine automatique
    with self.assertRaises(studio.Refused):
        self.workshop.start({"kind": "generate", "task": "minutes", "n": 10, "focus": "inconnu"})

# train
def test_a_progress_point(self):
    self.assertEqual(train.progress_point(10, 40, {"loss": 1.234, "epoch": 0.5, "learning_rate": 2e-4}),
                     {"step": 10, "total": 40, "loss": 1.234, "epoch": 0.5, "learning_rate": 2e-4, "memory_used": None, "memory_total": None})
```

Le faux `FakeRunner` de `test_studio.py` accepte et garde `after`.

- [ ] **Step 2: Lancer et voir échouer.**
- [ ] **Step 3: Implémenter.** La dépendance tient dans `Runner` : un dictionnaire des tâches qui attendent, nourri à la fin de `_work()`. `job.json` garde `"after"` pour la reprise.
- [ ] **Step 4: Lancer toute la suite**, puis l'enchaînement réel du test rapide, par l'atelier : `POST /api/start {"kind": "train", "smoke": true}`. Attendu : deux tâches, la seconde passe de `waiting` à `running` puis `done`, et `history.jsonl` de la première contient 3 points.
- [ ] **Step 5: Commit** `feat(studio): chain training into its marks, keep its history`

---

### Task 9: Écrans

**Files:**
- Modify: `notitia_train/ui/app.js`, `notitia_train/ui/style.css`
- Référence visuelle : `docs/conception/2026-11-27-maquettes.html` (validée)

**Interfaces:**
- Consumes: `GET /api/bulletin?model=`, `GET /api/marks` (`checks`, `cases`, `categories`), `GET /api/job` (`history`, `hint`), `GET /api/state` (`posts[].focus`, `posts[].cost_per_example`, `config.evaluation`), `POST /api/start` (`train` avec `test_after` ; `generate` avec `focus`, `for_test`).

- [ ] **Step 1: Page Bulletin** (`view.page = "bulletin"`, `view.model`), comme la maquette 2 :
  - l'en-tête, avec les boutons Promouvoir, Exporter en PDF (`window.print()`) et Nouvelles données ;
  - la bannière du verdict : rouge pour « Pas encore prêt », verte pour « Prêt », grise pour « Verdict impossible », avec ses raisons ;
  - par poste, la carte des notes comparées ;
  - la carte Taille, avec « estimation » et « sur cette machine » écrits à côté des chiffres concernés ;
  - les tests (ratés d'abord, badge « critique », « réussis / cas », « peu de cas » sous 5, et « aucun cas » grisé) ;
  - les cas d'école ;
  - les erreurs par type, avec le bouton Cibler quand `focus` existe ;
  - les 3 pires réponses côte à côte ;
  - « À renoter » quand un poste est `stale`, avec le bouton qui lance `evaluate --references`.

  Le bulletin s'ouvre :
  - depuis la page Noter, par un bouton « Bulletin » sur la ligne d'un modèle ;
  - depuis l'Accueil, par la carte « Noter », qui mène au dernier bulletin ;
  - tout seul, à la fin d'un enchaînement dont la tâche `bulletin` réussit, si l'utilisateur est sur Entraîner ou Tâches. Ailleurs, un message bref propose « Voir le bulletin ».

  Ajouter un `@media print` : pas de barre latérale ni de boutons, et les cartes ne sont pas coupées.
- [ ] **Step 2: Panneau Nouvelles données**, un seul composant qui remplace le panneau Générer actuel de la page Données. On y règle :
  - le poste ;
  - le nombre d'exemples ;
  - le ciblage (« Aucun », puis `posts[].focus`) ;
  - l'usage, « Pour l'entraînement » ou « Pour le test seulement ».

  Il affiche le coût estimé (`n × cost_per_example`, par exemple « ≈ 0,05 $ »), la commande `run generate …` correspondante, et la phrase sur les références à renoter quand « pour le test » est choisi. On l'ouvre depuis Données, Entraîner, le Bulletin et chaque bouton Cibler, qui préremplit le ciblage et 50 exemples.
- [ ] **Step 3: Onglet Tests de la page Noter.**
  - Pour le modèle choisi, la liste des tests (comme dans le bulletin) et les erreurs par type.
  - Un test raté se déplie et liste ses cas ratés avec leur raison ; cliquer sur un cas ouvre la réponse détaillée existante (`markCard`).
- [ ] **Step 4: Entraînement en direct** sur la page Entraîner, quand une tâche `train` est active, comme la maquette 1 :
  - la progression en pourcentage et l'étape sur le total ;
  - le temps restant et l'heure de fin, tirés du rythme entre le premier et le dernier point d'historique ;
  - la courbe d'erreur en SVG, dans la même forme que `sparkline` mais plus grande ;
  - la mémoire, le passage, les exemples, et le coût seulement si `gpu_cost_per_hour` est dans la recette ;
  - les quatre étapes (préparer, entraîner, tester, bulletin), l'état de chacune venant des tâches liées ;
  - le journal replié ;
  - `hint` affiché dans une note ambre quand il existe.

  La case « Tester à la fin », cochée par défaut selon `config.evaluation.after_training`, se trouve à côté du bouton Entraîner. La page Tâches montre la même courbe pour une tâche `train`.
- [ ] **Step 5: Vérifier par capture**, avec l'atelier lancé (`.\run studio --no-browser`) et Edge sans fenêtre, en thème clair et en thème sombre, sur les pages Bulletin, Noter (onglet Tests), Entraîner pendant le test rapide enchaîné, et le panneau Nouvelles données. Chaque capture doit ressembler à la maquette, sans erreur dans la page ni débordement à 1 440 px comme à 520 px.
- [ ] **Step 6: Commit** `feat(ui): report, tests, targeted data and live training screens`

---

### Task 10: Documentation et vérification de bout en bout

**Files:**
- Modify: `README.md` (pages, commandes `run bulletin` et options de `run generate`, section « Les notes » complétée par les tests et le verdict), `docs/atelier-suite.md` (fait et reste à faire)

- [ ] **Step 1: Bout en bout sur ce PC.**
  1. `.\run generate --task minutes --n 20 --for-test` ;
  2. `.\run evaluate --model gateway:notitia-fast --model gateway:notitia-smart --references` ;
  3. `.\run bulletin --model gateway:notitia-fast`.

  Attendu : un verdict, des tests avec au moins 5 cas pour `no_invented_action`, des catégories, et le bulletin lisible dans l'atelier.
- [ ] **Step 2: Enchaînement du test rapide depuis l'atelier** (bouton Entraîner, « Test rapide », « Tester à la fin » cochée) : la page passe d'elle-même de la progression aux notes, sans clic.
- [ ] **Step 3: Mettre à jour le README et `docs/atelier-suite.md`.** Dans `atelier-suite.md`, noter ce qui reste : l'enchaînement complet sur une carte graphique, et le poste Transcription.
- [ ] **Step 4: Lancer toute la suite** : tout passe.
- [ ] **Step 5: Commit** `docs: describe behaviour tests, the report and targeted data`
