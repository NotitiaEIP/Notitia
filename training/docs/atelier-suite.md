# L'atelier : ce qui est fait, comment le lancer, ce qui reste

État au 2 décembre 2026. L'atelier vit maintenant dans le repo de l'app, dossier `training/` ; son historique Git détaillé reste dans l'ancien repo `notitia-training`. Le README décrit l'atelier en entier ; ce fichier dit ce qui a été réellement vérifié et ce qui reste à faire.

## En bref

Le dépôt est devenu un atelier tout-en-un. Chaque travail que l'app confie à un modèle est un **poste** : on fabrique ses données, on entraîne un module LoRA, on le teste, et on le prépare pour l'app.

| Étape | Commande | Page de l'atelier |
| --- | --- | --- |
| Fabriquer les données, ciblées ou pour le test | `run generate --task minutes` / `--task answer` (`--focus`, `--for-test`) | Données |
| Étiqueter des exemples venus d'ailleurs | `run label` | Données |
| Entraîner (PC avec RTX), et suivre en direct | `run train` | Entraîner |
| Noter, avec les tests de comportement | `run evaluate --references`, `run board` | Noter |
| Dire si un modèle est prêt pour l'app | `run bulletin --model run` | Bulletin |
| Essayer sur son propre texte | `run try <fichier>` | Essayer |
| Préparer pour l'app | `run package` | Entraîner |
| Brancher sur le build de test de l'app | `run serve` | Entraîner |

## Le lancer

Double-clic sur **`atelier.bat`** (sous Linux : `./atelier.sh`) : installation la première fois, `run check`, puis l'atelier sur http://127.0.0.1:8766.

Sur le PC de ton pote, avec RTX, après un `git pull` : page Entraîner, bouton **Entraîner** avec « Tester à la fin » coché. Les notes puis le bulletin s'enchaînent seuls. Au terminal, c'est la même chose en trois commandes :

```
.\run train
.\run evaluate --model run --model base --references
.\run bulletin --model run
```

Si le bulletin dit « Prêt pour l'app » : `.\run board --promote run`, puis `.\run package`. Il t'envoie ensuite le `.zip` de `outputs/packages/`, ou fait `run pack` pour que tu lances `run unpack` puis `run evaluate` chez toi.

## Les gros modèles

`.env` contient `AI_API_KEY_TRAINING`, une clé DeepInfra : le professeur, les relecteurs et les modèles de repère y sont appelés sous les noms du kit, `notitia-smart` (DeepSeek V4 Flash) et `notitia-fast` (Mistral Small 3.2 24B). La passerelle de l'app ne sert plus qu'à `run serve`, et de secours quand la clé DeepInfra manque. La passerelle était injoignable depuis ce PC le 27 novembre ; DeepInfra répond.

## Les données aujourd'hui

- **Compte rendu :** 340 réunions inventées, dont 337 sûres. Chaque réunion part d'un plan tiré au sort : la bonne réponse (décisions, actions, responsables, dates calculées par le code) est connue d'avance.
- **Réponse avec sources :** 300 questions écrites sur ces réunions, dont 277 sûres.
- **Pour le test :** 45 réunions, dont 22 écrites pour le test seulement le 27 et le 30 novembre (0,018 $), et 36 questions, dont 20 pour le test seulement. S'y ajoutent 10 cas écrits à la main (`data/<poste>/cases.jsonl`), jamais appris.
- **À relire dans la page Données :** 1 réunion et 23 questions.

## Le premier module

`notitia-proto`, entraîné le 2 décembre sur la RTX : 132 étapes, deux passages sur 283 réunions et 241 questions. 9 réunions plus longues que `max_length` ont été écartées. Le module pèse 35 Mo, et environ 1,1 Go en 4 bits avec Qwen3-1.7B ; il écrit 14 mots par seconde sur le PC qui l'a noté. Ces données sont celles du repo : `run train` sur ce jeu redonne les empreintes de sa fiche.

| Modèle | Compte rendu | Réponse avec sources |
| --- | --- | --- |
| notitia-proto | 91 % | 88 % |
| Qwen3-1.7B sans module | 32 % | 69 % |
| notitia-smart (DeepSeek V4 Flash) | 60 % | 89 % |
| notitia-fast (Mistral Small 24B) | 78 % | 98 % |

Son bulletin dit **« Pas encore prêt »** : il prend une tâche déjà faite pour une action (1 cas sur 7) et donne une tâche à un absent cité (1 sur 9), et il répond 3 fois sur 14 quand il fallait se taire. Les gros modèles ne font aucune de ces erreurs. Sa plus grosse faiblesse reste les dates : 29 échéances mal calculées.

## Les notes des gros modèles

Le 30 novembre, sur le jeu de test d'alors, par DeepInfra :

| Modèle | Compte rendu | Réponse avec sources |
| --- | --- | --- |
| notitia-smart (DeepSeek V4 Flash) | 68 % | 85 % |
| notitia-fast (Mistral Small 24B) | 65 % | 98 % |
| Qwen3-1.7B sans module (ancien jeu, 14 novembre) | 39 % | 85 % |

Le bulletin de `notitia-fast`, face à DeepSeek, dit **« Pas encore prêt »** : il prend une idée refusée pour une décision (1 cas sur 5), un « il faudrait » pour une action (1 sur 4), et répond une fois quand il fallait se taire (1 sur 7). DeepSeek ne fait aucune de ces trois erreurs. C'est la barre que le module entraîné devra passer.

Ce que les réponses ratées montrent :

- **La langue :** Mistral écrit son résumé en anglais presque à chaque fois (17 résumés sur 20 au premier passage), ce que l'app afficherait tel quel. Le prompt de l'app est en anglais et dit seulement « in French » : ça mérite une issue côté app.
- **Les dates :** les deux modèles se trompent encore souvent. Ils calculent mal « jeudi » ou « mardi de la semaine prochaine », et écrivent une date pour « dès que possible ». Les dates attendues, elles, sont justes : le module peut apprendre ce que les gros modèles ratent.
- **Les responsables :** toujours justes (100 %).

## Ce qui a été vérifié

- **Tests :** les 111 tests passent : `.venv\Scripts\python -X utf8 -m unittest discover -s tests -t .`
- **Prompts :** ceux des deux postes sont identiques à ceux de l'app, et un test échoue si l'app change ou déplace le sien. Le compte rendu suit le cœur Rust (`core/src/minutes/prompt.rs`) : chaque décision et chaque action donne l'heure de sa ligne, et une décision sans ligne retrouvée est écartée, comme dans l'app.
- **Tests de comportement :** les références de chaque échantillon et de chaque cas écrit à la main passent tous leurs tests ; une réponse qui nomme un volontaire anonyme, ou date une échéance floue, rate le bon test avec la bonne raison.
- **Notes et références :** `run evaluate --references` a noté les deux gros modèles par DeepInfra. Au second passage, DeepSeek n'a pas été rappelé sur les questions : ses notes sur le même jeu ont servi telles quelles. Un gros modèle qui ne répond pas (coupure réseau, essayé le 27) est signalé, sans faire perdre les autres notes.
- **Données ciblées :** `run generate --task minutes --n 3 --focus dates --for-test` a écrit 3 réunions sûres aux échéances toutes précises, pour 0,003 $ (estimé : 0,003 $). Sans ciblage, le tirage des plans est identique à avant : les anciens exemples restent reproductibles.
- **Chaîne d'entraînement :** dans l'atelier, « Test rapide » avec « Tester à la fin » entraîne puis note sans clic de plus ; la carte en direct suit la progression, la courbe d'erreur et les quatre étapes.
- **L'atelier :** les pages Bulletin, Noter (onglet Tests et erreurs), Données (panneau Nouvelles données), Entraîner et Tâches s'affichent sans erreur, en clair et en sombre, à 1 440 et 520 px ; le bulletin s'imprime en clair, sans barre latérale ni boutons.
- **Le reste,** vérifié le 14 novembre : `run package`, `run serve`, `run label`, l'attente sur la limite d'appels.

## Ce qui reste

1. **Corriger ce que le bulletin du premier module montre :** les dates (`--focus dates`), puis les pièges `deja_fait` et `absent_cite`, et se taire quand les passages ne répondent pas (`--focus muettes`), avant de réentraîner.
2. **26 questions du mauvais côté :** 10 questions d'entraînement sont tirées de réunions du test, et 16 questions de test de réunions d'entraînement. Le module voit donc quelques lignes de réunions de test pendant l'entraînement. Les nouvelles questions suivent leur réunion ; pour les anciennes, il faut décider de les déplacer, ce qui change le jeu de test des réponses.
3. **Peu de cas par piège :** les tests de pièges n'ont que 1 à 5 cas chacun. `run generate --task minutes --n 20 --for-test --focus pieges:<type>` en ajoute, environ 0,02 $ par piège.
4. **Relire la réunion et les 23 questions à relire** dans la page Données (bouton « Garder » ou « Écarter »).
5. **Plus de données :** 340 réunions aujourd'hui ; 500 de plus par poste coûtent environ 0,45 $ (`run generate --task minutes --n 500`).
6. **`run serve` avec un vrai téléphone :** jamais essayé. Android refuse le HTTP en clair par défaut, et l'app attend 60 s au plus : il faut le PC avec RTX et un tunnel HTTPS.
7. **`run label` et les dates :** quand les deux modèles se trompent pareil sur une date, l'exemple passe « sûr » quand même. Vérifie les dates des exemples étiquetés.
8. **`data/legacy/` :** les 198 réunions de l'ancien format (Markdown) ne servent plus et ne sont pas venues dans ce repo. Elles restent dans l'ancien repo `notitia-training`, si un jour on veut les ajouter comme transcriptions sans référence puis lancer `run label`.

## Plus tard

- GGUF 4 bits, et note du modèle converti : `run package --gguf` écrit un GGUF 8 bits que le cœur fait tourner sur le téléphone, mais le jeu de test n'est rejoué qu'avant la conversion.
- Compte rendu par tranches pour les réunions d'une heure (US-36). Le cœur découpe déjà une longue réunion (« Part 2 of 5 ») puis fusionne les résumés (`merging`) : l'atelier n'entraîne encore que la réunion entière.
- Postes Recherche (vecteurs), Transcription (banc de mesure sur T-91) et Ordre du jour. Un poste nomme lui-même ses tests, ses erreurs et ses ciblages : l'atelier et le bulletin l'accueillent sans changement.
- Côté app : le cœur écrit les comptes rendus avec le GGUF (`docs/adr/0026-llama.md`) ; les réponses avec sources passent encore par un moteur prêté, et l'app ne lit pas encore `fiche.json` pour savoir quel module tient quel poste.
