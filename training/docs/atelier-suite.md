# L'atelier : ce qui est fait, comment le lancer, ce qui reste

État au 25 décembre 2026. L'atelier vit maintenant dans le repo de l'app, dossier `training/` ; son historique Git détaillé reste dans l'ancien repo `notitia-training`. Le README décrit l'atelier en entier ; ce fichier dit ce qui a été réellement vérifié et ce qui reste à faire.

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

### Le prochain entraînement, sur le PC avec la RTX 5070

Il n'y a rien à préparer : les données et les réglages sont dans le repo.

1. `git pull`, puis double-clic sur **`training/atelier.bat`**. La première fois, il installe tout, puis `run check` doit afficher la carte et « Mémoire GPU suffisante ».
2. Facultatif : une clé DeepInfra dans `AI_API_KEY_TRAINING` du fichier `.env`. Sans elle, le module est entraîné et noté, mais le bulletin dit « Verdict impossible » : personne ne note les gros modèles auxquels le comparer.
3. Page **Entraîner**, bouton **Entraîner**, « Tester à la fin » coché. Pas « Reprendre » : il continue un entraînement interrompu. Ne change pas le nom `notitia-proto` : l'app ne propose que les fichiers `notitia-*.gguf`.
4. Laisse la fenêtre ouverte et le PC sur secteur. Les notes puis le bulletin s'enchaînent seuls.
5. Dans `training/`, `.\run pack` écrit `outputs/notitia-proto-etape-<n>.zip` : envoie-le, avec le bulletin de `reports/`.

Celui qui reçoit le zip lance, dans `training/`, `.\run unpack <fichier.zip>` puis `.\run package --gguf`. Le `LISEZMOI.md` du paquet donne les trois commandes qui posent le modèle sur un téléphone. Si `sentencepiece` manque, relance d'abord `install.bat`.

Au terminal, l'étape 3 tient en trois commandes :

```
.\run train
.\run evaluate --model run --model base --references
.\run bulletin --model run
```

Si le bulletin dit « Prêt pour l'app » : `.\run board --promote run`, puis `.\run package`. Il t'envoie ensuite le `.zip` de `outputs/packages/`, ou fait `run pack` pour que tu lances `run unpack` puis `run evaluate` chez toi.

## Les gros modèles

`.env` contient `AI_API_KEY_TRAINING`, une clé DeepInfra : le professeur, les relecteurs et les modèles de repère y sont appelés sous les noms du kit, `notitia-smart` (DeepSeek V4 Flash) et `notitia-fast` (Mistral Small 3.2 24B). La passerelle de l'app ne sert plus qu'à `run serve`, et de secours quand la clé DeepInfra manque. La passerelle était injoignable depuis ce PC le 27 novembre ; DeepInfra répond.

## Les données aujourd'hui

- **Compte rendu :** 1 345 réunions inventées, dont 1 342 sûres : 1 212 pour l'entraînement, 130 pour le test. 26 dépassent `max_length` et ne sont pas apprises. Chaque réunion part d'un plan tiré au sort : la bonne réponse (décisions, actions, responsables, dates calculées par le code) est connue d'avance.
- **Réponse avec sources :** 1 412 questions, dont 1 387 sûres : 1 241 pour l'entraînement, 146 pour le test.
- **Pour le test :** 22 des 130 réunions ont été écrites pour le test seulement, le 27 et le 30 novembre (0,018 $). S'y ajoutent 14 cas écrits à la main (`data/<poste>/cases.jsonl`), jamais appris.
- **À relire dans la page Données :** 1 réunion et 25 questions.

### Les 1 005 réunions et 1 025 questions du 25 décembre

Elles ont coûté **0,93 $** (T-175), en une demi-heure environ.

- **Ciblées sur ce que le premier module rate :** 194 réunions aux échéances précises, 81 avec une tâche déjà faite, 70 avec un absent cité, et 392 questions où il faut se taire.
- **Ce qui n'est pas entré dans le repo :** les 5 réunions et 256 questions que la relecture par les deux modèles n'a pas trouvées sûres, 9 questions où traînait un numéro de passage, et 10 questions trop vagues ou dont la réponse passait à côté de la date.
- **Un échantillon de 30 réunions et 30 questions,** tiré au hasard, a servi à trouver ces derniers défauts, cherchés ensuite dans toutes les nouvelles questions.

### Les questions, telles que le téléphone les pose

Le 24 décembre, les 300 questions ont été reposées sous la forme de l'app. Avant, le module apprenait sur des phrases d'environ 15 mots, avec le prénom de celui qui parle ; le cœur lui donne des passages d'environ 70 mots, sans prénom, presque toujours quatre, tirés de plusieurs réunions.

- **La réponse n'a pas changé**, seulement les passages et leurs numéros. Une relance à laquelle plus aucun passage ne répond a été retirée.
- **87 questions où il faut se taire** ont été ajoutées : la question d'un autre exemple sans le passage qui y répond (59), un « qui » que rien ne nomme (4), une question sans rapport avec les réunions (24). Il faut se taire dans 43 % des questions apprises, à peu près autant avec que sans prénom affiché.
- **26 questions étaient du mauvais côté** : elles ont rejoint celui de leur réunion, et un test vérifie qu'aucune question ne montre une réunion de l'autre côté.
- **Ce que personne n'a relu :** cette conversion suit des règles écrites en code, et une partie seulement a été relue à la main. Le second modèle ne l'a pas revérifiée ; il relit les questions fabriquées depuis.

## Le premier module

`notitia-proto`, entraîné le 2 décembre sur la RTX : 132 étapes, deux passages sur 283 réunions et 241 questions. 9 réunions plus longues que `max_length` ont été écartées. Le module pèse 35 Mo, et environ 1,1 Go en 4 bits avec Qwen3-1.7B ; il écrit 14 mots par seconde sur le PC qui l'a noté. Les réunions sont celles du repo ; les questions ont changé de forme depuis, donc ses 88 % ne se comparent pas aux notes du prochain module. Sur les 44 questions d'aujourd'hui il a **74 %** : il répond toujours quand il le faut, mais ne se tait que 14 fois sur 24. C'est la note à battre, sur ces 44 questions-là : le test en compte 146 depuis le 25 décembre, donc ce module doit y être renoté avant de le comparer au prochain.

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

- **Tests :** les 124 tests passent : `.venv\Scripts\python -X utf8 -m unittest discover -s tests -t .`
- **Prompts :** ceux des deux postes sont identiques à ceux de l'app, et un test échoue si l'app change ou déplace le sien. Le compte rendu suit le cœur Rust (`core/src/minutes/prompt.rs`) : chaque décision et chaque action donne l'heure de sa ligne, et une décision sans ligne retrouvée est écartée, comme dans l'app.
- **Tests de comportement :** les références de chaque échantillon et de chaque cas écrit à la main passent tous leurs tests ; une réponse qui nomme un volontaire anonyme, ou date une échéance floue, rate le bon test avec la bonne raison.
- **Notes et références :** `run evaluate --references` a noté les deux gros modèles par DeepInfra. Au second passage, DeepSeek n'a pas été rappelé sur les questions : ses notes sur le même jeu ont servi telles quelles. Un gros modèle qui ne répond pas (coupure réseau, essayé le 27) est signalé, sans faire perdre les autres notes.
- **Données ciblées :** `run generate --task minutes --n 3 --focus dates --for-test` a écrit 3 réunions sûres aux échéances toutes précises, pour 0,003 $ (estimé : 0,003 $). Sans ciblage, le tirage des plans est identique à avant : les anciens exemples restent reproductibles.
- **Chaîne d'entraînement :** dans l'atelier, « Test rapide » avec « Tester à la fin » entraîne puis note sans clic de plus ; la carte en direct suit la progression, la courbe d'erreur et les quatre étapes.
- **L'atelier :** les pages Bulletin, Noter (onglet Tests et erreurs), Données (panneau Nouvelles données), Entraîner et Tâches s'affichent sans erreur, en clair et en sombre, à 1 440 et 520 px ; le bulletin s'imprime en clair, sans barre latérale ni boutons.
- **Le reste,** vérifié le 14 novembre : `run package`, `run serve`, `run label`, l'attente sur la limite d'appels.

## Ce qui reste

1. **Réentraîner (T-174, #442) :** les données ciblées sur les dates, les pièges `deja_fait` et `absent_cite`, et les questions sans réponse sont prêtes. Il y a 2 427 exemples à apprendre au lieu de 601 : compte environ quatre fois plus de temps que si tu entraînais sur ceux d'avant.
2. **Un modèle de vecteurs dans le cœur :** l'app cherche les passages d'une question par leurs vecteurs, et le cœur n'a pas encore de moteur pour les faire (`docs/adr/0023-recherche.md`). Sur Android et sur l'ordinateur, sans la passerelle de test, une question reste donc sans réponse, quel que soit le module (T-173, #441).
3. **Relire la réunion et les 25 questions à relire** dans la page Données (bouton « Garder » ou « Écarter »).
4. **Plus de données :** 500 réunions de plus coûtent environ 0,42 $ (`run generate --task minutes --n 500`), 500 questions environ 0,04 $, dont une sur cinq est écartée.
5. **`run serve` avec un vrai téléphone :** jamais essayé. Android refuse le HTTP en clair par défaut, et l'app attend 60 s au plus : il faut le PC avec RTX et un tunnel HTTPS.
6. **`run label` et les dates :** quand les deux modèles se trompent pareil sur une date, l'exemple passe « sûr » quand même. Vérifie les dates des exemples étiquetés.
7. **`data/legacy/` :** les 198 réunions de l'ancien format (Markdown) ne servent plus et ne sont pas venues dans ce repo. Elles restent dans l'ancien repo `notitia-training`, si un jour on veut les ajouter comme transcriptions sans référence puis lancer `run label`.

## Plus tard

- GGUF 4 bits, et note du modèle converti : `run package --gguf` écrit un GGUF 8 bits que le cœur fait tourner sur le téléphone, mais le jeu de test n'est rejoué qu'avant la conversion.
- Compte rendu par tranches pour les réunions d'une heure (US-36). Le cœur découpe déjà une longue réunion (« Part 2 of 5 ») puis fusionne les résumés (`merging`) : l'atelier n'entraîne encore que la réunion entière.
- Postes Recherche (vecteurs), Transcription (banc de mesure sur T-91) et Ordre du jour. Un poste nomme lui-même ses tests, ses erreurs et ses ciblages : l'atelier et le bulletin l'accueillent sans changement.
- Côté app : le cœur écrit les comptes rendus avec le GGUF (`docs/adr/0026-llama.md`) ; les réponses avec sources passent encore par un moteur prêté, et l'app ne lit pas encore `fiche.json` pour savoir quel module tient quel poste.
