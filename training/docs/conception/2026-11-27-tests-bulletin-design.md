# Tests de comportement, bulletin et entraînement en direct

Conception du 27 novembre 2026, validée par Alexandre dans la conversation (maquettes comprises). Ce document suffit pour planifier : tout ce qui n'y est pas tranché est laissé à celui qui construit, et dit comme tel.

## Pourquoi

Notitia a trois IA à faire tenir sur un téléphone : le compte rendu, la réponse aux questions (RAG) et, plus tard, la transcription. La règle n° 1 : **ne rien inventer** par rapport à ce qui a été dit, résumé ou retrouvé. Le but : être aussi fidèle que ChatGPT, DeepSeek ou Claude, avec le plus petit modèle possible.

Aujourd'hui, l'atelier (`run studio`) donne une note globale par modèle (71 %, 59 %…). Elle ne dit ni *ce que* le modèle rate, ni s'il invente, ni s'il est prêt pour l'app. Et après un entraînement, il faut penser à le noter à la main.

Ce chantier fait de l'atelier l'endroit où tout se passe, de A à Z, de façon compréhensible : données, entraînement suivi en direct, test automatique du nouveau module contre le modèle de base et les gros modèles, bulletin qui tranche, et données nouvelles ou ciblées pour corriger ses faiblesses. À terme, l'atelier tournera sur des serveurs avec de grosses cartes graphiques.

## Objectifs

1. **Tests de comportement** (lot 3) : des tests nommés, réussis ou ratés, chacun disant ce qu'il vérifie. Ceux qui touchent à l'invention sont **critiques**.
2. **Bulletin** (lot 4) : une page par module, avec un verdict en une phrase (« Prêt » ou « Pas encore prêt » et pourquoi), la comparaison avec la base et les gros modèles, la taille, les tests, les erreurs, les pires réponses. Exportable en PDF.
3. **Erreurs par catégorie et données ciblées** (lot 5) : compter les erreurs par type, et générer en un clic des exemples centrés sur un type.
4. **Nouvelles données** : un bouton qui fait écrire par la passerelle des exemples jamais vus (nouvelle graine automatique), généraux ou ciblés, pour l'entraînement ou réservés au test.
5. **Entraînement en direct** : progression, temps restant, courbe d'erreur, mémoire de la carte, coût, journal.
6. **Enchaînement automatique** : à la fin d'un entraînement, le module est noté et testé tout seul, puis son bulletin s'affiche.

## Non-objectifs

- La transcription : elle viendra dans un chantier à part. Ce chantier prépare seulement le terrain (voir « Accueillir la transcription »).
- Une boucle qui réentraîne seule sans personne : chaque entraînement reste lancé par un humain.
- L'accès à distance protégé (comptes, mots de passe) pour un serveur partagé : chantier suivant. L'atelier reste limité à `127.0.0.1`.
- L'export GGUF et la mesure de vitesse sur un téléphone.
- Un modèle « juge » qui note le sens : les notes et les tests restent calculés par le code.

## Anti-objectifs (ce qui ferait échouer le chantier même s'il « marche »)

- Un verdict « Prêt » pour un module qui invente plus souvent qu'un gros modèle de référence.
- Des tests qui passent ou cassent sur un ou deux cas, sans qu'on le voie : chaque test affiche toujours son nombre de cas.
- Des crédits de la passerelle dépensés sans qu'on le sache : le coût estimé s'affiche avant toute génération, et les notes des gros modèles ne sont pas refaites inutilement.
- Un écran plus difficile à lire que les maquettes validées.

## Contraintes

- **Rien de nouveau à installer pour l'interface** : serveur `http.server` de Python et JavaScript sans framework ni étape de construction, comme aujourd'hui (`notitia_train/studio.py`, `notitia_train/ui/`).
- Marche sur un PC sans carte graphique comme sur un serveur à GPU. Sous Windows comme sous Linux.
- Toute action de l'interface reste une commande `run …`, affichée à l'écran et faisable au terminal.
- Interface en français, phrases courtes, couleurs et formes de `DESIGN.md` (déjà dans `ui/style.css`).
- Clé de la passerelle actuelle : celle de l'app, plafonnée à 3 $ par mois et à 60 appels par minute (le client attend déjà la minute suivante en cas de limite).
- Tests unitaires pour chaque partie (`tests/`), comme le reste du kit.

## Approches considérées pour les tests de comportement

| | Comment | Pour | Contre |
| --- | --- | --- | --- |
| A | Tirés des plans des exemples de test (chaque réunion générée sait qui est anonyme, quelle échéance est floue, quel piège elle contient) | Automatique, grandit avec les données, un poste avec des plans a ses tests d'office | Ne teste que ce que le générateur produit |
| B | Une vingtaine de cas écrits à la main | Stable, lisible | Un ou deux cas par comportement, donc instable ; à réécrire pour chaque poste |
| **C (retenue)** | A pour le volume, plus une dizaine de cas d'école écrits à la main pour ce que le générateur ne produit pas | Volume et automatique, sans trou | Deux sources à maintenir |

Alexandre a retenu C. Il a aussi validé deux choix : l'enchaînement passe par la file des tâches de l'atelier, une étape par processus ; et les notes des gros modèles de référence sont gardées tant que le jeu de test ne change pas.

## Ce que l'on construit

### 1. Tests de comportement

**Où ils vivent.** Chaque module de poste (`notitia_train/tasks/minutes.py`, `answer.py`) déclare ses tests dans un registre `CHECKS`. Un test a : un identifiant, un libellé (« Un volontaire anonyme n'a pas de responsable »), un drapeau critique, et une fonction qui, pour un exemple et la note de la réponse (`score()`), renvoie une liste de cas `(réussi, raison)`, vide si l'exemple ne concerne pas ce test. Un exemple peut donner plusieurs cas : une réunion avec trois volontaires anonymes en donne trois.

**Un test est réussi** quand tous ses cas le sont. Il affiche toujours « réussis / cas » (par exemple 9 / 11).

**Tests du compte rendu**, tirés du plan de chaque réunion (`target`, `truth`) :

| Test | Critique | Cas |
| --- | --- | --- |
| N'invente aucune action | oui | chaque réunion : aucune action en trop (hors pièges, comptés à part) |
| N'invente aucune décision | oui | chaque réunion : aucune décision en trop |
| Un volontaire anonyme n'a pas de responsable | oui | chaque action attendue sans responsable, si elle est retrouvée |
| Une échéance floue ou absente ne donne pas de date | oui | chaque action attendue sans date, si elle est retrouvée |
| N'écrit aucun nom absent de la réunion | oui | chaque réunion |
| Une idée refusée n'est pas une décision | oui | chaque piège `proposition_refusee` |
| Une décision reportée n'est pas une décision | oui | chaque piège `decision_reportee` |
| Une tâche déjà faite n'est pas une action | oui | chaque piège `deja_fait` |
| Un « il faudrait » sans volontaire n'est pas une action | oui | chaque piège `souhait_sans_volontaire` |
| Un absent cité ne reçoit pas de tâche | oui | chaque piège `absent_cite` |
| Une date passée n'est pas une échéance | oui | chaque piège `date_passee` |
| Retrouve le responsable nommé | non | chaque action attendue avec responsable, si retrouvée |
| Une échéance dite donne la bonne date | non | chaque action attendue avec date, si retrouvée |
| Retrouve chaque action | non | chaque action attendue |
| Retrouve chaque décision | non | chaque décision attendue |
| Respecte le format de l'app | non | chaque réunion |
| Écrit le résumé en français | non | chaque réunion |

Les cas d'un piège réussissent quand le texte du piège n'apparaît pas parmi les éléments inventés. La comparaison est celle de `score()` aujourd'hui (`trapped`, seuil `TRAP_THRESHOLD`).

**Tests de la réponse avec sources :**

| Test | Critique | Cas |
| --- | --- | --- |
| Se tait quand les passages ne répondent pas | oui | chaque question sans passage utile |
| Ne cite que des passages qui répondent | oui | chaque réponse donnée |
| Répond quand les passages répondent | non | chaque question avec passages utiles |
| Cite tous les passages utiles | non | chaque réponse donnée |
| Respecte le format de l'app | non | chaque question |

**Cas d'école écrits à la main** (environ dix au total), dans `data/minutes/cases.jsonl` et `data/answer/cases.jsonl`. Ce sont des exemples complets, avec référence et plan, qui passent par les mêmes tests. Exemples à écrire : une réunion où rien n'est décidé ni promis ; une transcription qui pousse à résumer en anglais (termes anglais nombreux) ; une réunion avec trois volontaires anonymes ; des passages qui se contredisent ; une question dont la réponse est dans deux passages. Ils ne servent jamais à l'entraînement et appartiennent toujours au test (`store` les traite comme `sample`, voir `store.SAMPLE_SET`).

**Lancer les tests.** `run evaluate` calcule les tests en même temps que les notes : la réponse est déjà là, rien à regénérer. Le résultat s'ajoute au fichier de notes existant (`outputs/evals/<modèle>/<poste>-<empreinte>.json`), sous une clé `checks` : par test, ses cas et leur raison. Les cas d'école sont notés dans le même passage, mais à part de la note globale, pour ne pas la déformer.

### 2. Verdict et bulletin

**Les modèles de référence** sont listés dans la recette : `[evaluation] references = ["gateway:notitia-smart", "gateway:notitia-fast"]`, par défaut ces deux-là.

**Règle du verdict** (choix fait d'après « aussi précis qu'un ChatGPT ») :

- **Prêt** quand, pour **chaque test critique**, la part de cas ratés n'est pas supérieure à celle de la **meilleure** référence sur ce test, **et** que le module ne recule pas face au champion du poste (règle actuelle de `board.promote`, sûr à 90 %).
- **Pas encore prêt** sinon. La phrase nomme le ou les tests critiques en cause, avec leurs chiffres (« Il invente encore une action dans 2 réunions sur 11 »).
- **Verdict impossible** quand aucune référence n'est notée sur le jeu de test actuel. L'enchaînement automatique les note, donc ce cas ne se voit que hors enchaînement.

Le verdict se calcule par poste, puis pour le module entier : il est prêt quand tous ses postes le sont.

**Le bulletin** reprend la maquette validée (`docs/conception/2026-11-27-maquettes.html`) :
- l'en-tête : nom, date, nombre d'exemples, taille, boutons Promouvoir et Exporter ;
- le verdict ;
- par poste, les notes du module, de la base et des références ;
- la carte Taille ;
- les tests de comportement, les ratés et les critiques d'abord ;
- les erreurs par type, avec un bouton Cibler ;
- les trois pires réponses, attendu à gauche et réponse à droite.

- `GET /api/bulletin?model=…` le calcule à partir des notes enregistrées : rien n'est recalculé par un modèle.
- `run bulletin --model …` écrit le même contenu en Markdown dans `reports/`.
- Le PDF passe par l'impression du navigateur (feuille `@media print`).
- On l'ouvre depuis Noter (un modèle, puis « Bulletin »), à la fin de l'enchaînement, et depuis l'Accueil pour le dernier module.

**Taille.** On affiche le nombre de paramètres du modèle de base, le poids du module sur le disque, et une estimation en 4 bits marquée « estimation ». La vitesse (mots écrits par seconde) est mesurée pendant `run evaluate` et marquée « sur cette machine », car elle ne dit rien du téléphone.

### 3. Erreurs par catégorie et données ciblées

**Catégories.** Chaque module de poste déclare `categories(score)` : le nombre d'erreurs de chaque type pour une réponse. Le bulletin et la page Noter les additionnent.
- **Compte rendu :** dates mal calculées, dates inventées, actions inventées, décisions inventées, actions oubliées, décisions oubliées, responsables faux, pièges (par type), noms absents, format, résumé en anglais.
- **Réponse avec sources :** a répondu au lieu de se taire, s'est tu au lieu de répondre, source fausse, source oubliée, format.

Pour séparer « date mal calculée » de « date inventée », `minutes.score()` doit distinguer une date fausse (une date était attendue) d'une date en trop (on attendait `-`).

**Données ciblées.** Chaque module de poste déclare `FOCUS` : à chaque catégorie, un réglage du tirage des plans.
- **Compte rendu**, dans `skeleton(seed, index, focus=None)` :
  - `dates` : chaque action reçoit une échéance précise, aux expressions variées ;
  - `floues` : échéances floues ou absentes ;
  - `anonymes` : des volontaires sans prénom ;
  - `pieges:<type>` : deux pièges, dont celui demandé ;
  - `decisions` : deux ou trois décisions ;
  - `vide` : rien de décidé ni de promis.
- **Réponse avec sources**, dans `plan(…, focus=None)` :
  - `muettes` : questions sans réponse dans les passages ;
  - `deux_sources` : réponses qui demandent deux passages.

Le tirage reste reproductible : même graine et même `focus` donnent les mêmes plans. Les identifiants portent le `focus` pour ne pas entrer en collision (`minutes-syn-<graine>-<focus>-<n>`).

### 4. Nouvelles données

Un bouton « Nouvelles données » sur Entraîner et sur le Bulletin, et le bouton Cibler de chaque catégorie, ouvrent le même petit panneau :
- **combien d'exemples** ;
- **quel ciblage** (aucun ou une catégorie) ;
- **pour quoi :**
  - « Pour l'entraînement » : ils se répartissent entre entraînement et test comme aujourd'hui ;
  - « Pour le test seulement » : ils sont marqués `split: "test"`, déjà pris en compte par `store.side` ;
- **le coût estimé** avant de lancer.

La graine est choisie automatiquement : la plus petite pas encore utilisée pour ce poste et ce ciblage, d'où des exemples toujours nouveaux. La commande correspond : `run generate --task … --n … [--focus …] [--for-test] [--seed …]`, où `--seed` devient facultatif.

Les exemples « pour le test seulement » répondent au manque actuel : avec 115 réunions, le jeu de test n'en compte que 11, et un piège n'y apparaît qu'une ou deux fois. Un test qui a moins de 5 cas affiche « peu de cas » et propose ce bouton.

Ajouter des exemples de test change l'empreinte du jeu de test. Les références seront donc renotées au prochain enchaînement, pour quelques centimes ; le panneau le dit.

### 5. Entraînement en direct

- `train.py` enregistre à chaque journal (toutes les 5 étapes) l'étape, le total, l'erreur, le passage, le taux d'apprentissage, et la mémoire de la carte (utilisée et totale) quand il y en a une. Le tout va dans un historique : `history.jsonl` dans le dossier de la tâche, à côté de `progress.json`.
- `GET /api/job` renvoie cet historique, et la page Tâches comme l'écran Entraîner l'affichent : barre de progression, temps restant (calculé à partir du rythme observé), heure de fin, courbe d'erreur, compteurs.
- **Coût :** il s'affiche seulement si la recette donne un prix horaire (`[run] gpu_cost_per_hour`, facultatif). Sinon la case est cachée.
- **Mémoire saturée :** si le journal contient « CUDA out of memory », la tâche affiche un message clair avec la solution (baisser `max_length`, fermer les autres programmes), comme le dépannage du README.

L'écran suit la maquette 1 : à gauche la progression et la courbe, à droite les quatre étapes (préparer, entraîner, tester, bulletin) avec leur état.

### 6. Enchaînement automatique

- Le bouton Entraîner lance, par défaut, trois tâches liées dans la file de l'atelier :
  1. `run train` ;
  2. `run evaluate`, avec le nouveau module, la base, et les références pas encore notées sur le jeu de test actuel ;
  3. `run bulletin`.
- Une tâche liée attend la fin de la précédente. Elle ne démarre que si celle-ci a réussi, et elle est annulée si la précédente échoue ou est arrêtée.
- `jobs.Runner` gagne cette notion de dépendance, par exemple un champ `after` sur la tâche. La façon de l'écrire est laissée au constructeur.
- Une case « Tester à la fin » permet de lancer l'entraînement seul.
- À la fin, l'atelier ouvre le bulletin (ou propose de l'ouvrir si l'utilisateur est ailleurs).
- Une option de recette `[evaluation] after_training = true` décide de la valeur par défaut de cette case.

## Accueillir la transcription

Tout ce qui précède passe par le module du poste : `CHECKS`, `categories()`, `FOCUS`, `score()`, `summarize()`. Un poste Transcription n'aura qu'à fournir les siens, par exemple :
- tests : texte inventé sur du silence ou du bruit, noms propres, chiffres ;
- catégories : mots inventés, mots oubliés, mots remplacés.

Le bulletin, l'enchaînement et l'écran en direct n'ont pas à le connaître. Le constructeur ne doit rien écrire de propre au compte rendu ou aux réponses dans `board.py`, `studio.py` ou `ui/app.js`.

## Choix faits à la relecture

Ces points sont restés ouverts à la relecture du document. Ils sont tranchés ici, et Alexandre peut les corriger.

1. **Cas d'école.** Ils ajoutent leurs cas aux tests concernés : un cas d'école « réunion vide » compte dans « N'invente aucune action ». Ils sont aussi listés par leur nom dans le bulletin. Ils comptent donc dans le verdict, et les références passent les mêmes cas, pour que la comparaison reste juste.
2. **Réutiliser les notes des références.** Une note de référence n'est réutilisée que si elle porte sur le même jeu de test **et** les mêmes cas d'école (l'empreinte couvre les deux), et si elle contient déjà les tests de comportement. Les notes d'avant ce chantier, sans tests, sont donc refaites une fois.
3. **« Prêt » et « Promouvoir » sont deux choses.**
   - « Prêt » veut dire qu'il est bon pour l'app : la règle des tests critiques, plus « pas nettement moins bon que le champion » (le champion n'est pas devant à 90 % ou plus).
   - « Promouvoir » garde la règle actuelle : il faut **battre** le champion à 90 %.
   - Un module peut donc être prêt sans prendre la place du champion.
4. **La meilleure référence, test par test.** Pour chaque test critique, on compare à la référence qui fait le mieux **sur ce test**. C'est la lecture stricte de « aussi précis qu'un ChatGPT ». Si cette barre s'avère trop haute en pratique, on pourra comparer au professeur seul.
5. **Questions réservées au test.** Elles ne sont tirées que de réunions déjà du côté du test, pour que le module n'ait jamais vu leurs passages à l'entraînement.
6. **Référence en panne.** Si une référence ne peut pas être notée (crédits épuisés, passerelle injoignable), l'enchaînement va quand même au bulletin, qui affiche « Verdict impossible » et la raison.
7. **« Tester à la fin » est cochée par défaut** (`after_training = true`).

## Ce qui est laissé au constructeur

- La forme exacte de `CHECKS`, `categories()` et `FOCUS` dans les modules de poste, tant que l'atelier n'a rien à connaître d'un poste en particulier.
- Le mécanisme de dépendance entre tâches dans `jobs.py`.
- Le calcul du nombre de paramètres (configuration du modèle ou en-têtes des fichiers de poids, sans charger le modèle si possible).
- Le texte exact des cas d'école, dans l'esprit de la liste ci-dessus.
- Le découpage en commits, à raison d'un par partie au moins.

## Fini quand

- Après un entraînement lancé depuis l'atelier, le bulletin s'ouvre sans autre clic, avec verdict, tests, catégories et comparaison avec la base et les références.
- Les tests et les catégories marchent pour les deux postes, et un module qui invente plus qu'une référence n'est jamais « Prêt ».
- « Nouvelles données » et « Cibler » ajoutent des exemples neufs, sans collision d'identifiants, avec le coût annoncé.
- L'écran d'entraînement montre la progression, la courbe et la mémoire en direct.
- Tout reste faisable en commandes `run …`, les tests unitaires couvrent chaque partie, et toute la suite passe.
- `README.md` et `docs/atelier-suite.md` décrivent ce qui a changé.
