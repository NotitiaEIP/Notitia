# Notitia Training

L'atelier où l'on entraîne les petits modèles de Notitia, ceux qui tourneront sur le téléphone des utilisateurs. Chaque travail que l'app confie à un modèle est un **poste** : on fabrique ses exemples, on l'entraîne avec le prompt exact de l'app, on le teste tout seul sur des exemples jamais vus, et un bulletin dit s'il est prêt pour l'app.

**La règle n° 1 :** un modèle n'invente rien par rapport à ce qu'il a entendu, résumé ou trouvé. Il doit être aussi sûr qu'un gros modèle (DeepSeek, Mistral) tout en restant assez petit pour un téléphone. Tout l'atelier mesure ces deux choses.

```
 Données ────────► Entraînement ────► Tests ─────────► Bulletin ────────► App
 écrites d'après    un module LoRA     notes, tests      prêt ou pas,       dossier du module
 un plan, relues    pour tous          de comportement,  et pourquoi,       avec sa fiche
 par deux modèles   les postes         erreurs par type  face aux gros      de poste
      ▲                                                  modèles
      └──── « Cibler » : de nouveaux exemples du genre d'erreur à corriger ◄────┘
```

Le prototype part de **Qwen3-1.7B** (licence Apache 2.0) et l'adapte en **LoRA** sur un portable avec une **RTX 5070 (8 Go)**. Le choix des serveurs pour l'entraînement final est dans [`docs/benchmark-serveurs-entrainement.pdf`](docs/benchmark-serveurs-entrainement.pdf).

## Sommaire

1. [Ce qui est en place](#ce-qui-est-en-place)
2. [Les postes](#les-postes)
3. [Installation, une fois par machine](#installation-une-fois-par-machine)
4. [Les données](#les-données)
5. [Les gros modèles](#les-gros-modèles)
6. [Les commandes](#les-commandes)
7. [La recette](#la-recette)
8. [Reprendre l'entraînement d'un collègue](#reprendre-lentraînement-dun-collègue)
9. [Ce qui va où](#ce-qui-va-où)
10. [Ordres de grandeur](#ordres-de-grandeur)
11. [Limites du prototype](#limites-du-prototype)
12. [Ajouter un poste](#ajouter-un-poste)
13. [Dépannage](#dépannage)

## Ce qui est en place

- **Des données sûres sans les écrire à la main** : le code tire le plan d'une réunion, un gros modèle l'écrit bloc par bloc, deux autres la relisent sans le plan. La bonne réponse est connue d'avance, dates comprises.
- **Des données ciblées** : plus d'échéances floues, de volontaires sans prénom, de pièges d'un type, de questions sans réponse… pour l'entraînement ou pour le test seulement, avec le coût affiché avant de lancer.
- **Des cas écrits à la main** que le générateur fabrique mal, jamais appris, toujours testés.
- **Un entraînement LoRA multi-postes**, avec un point de sauvegarde toutes les 25 étapes, qui se reprend sur une autre machine.
- **Les vraies réunions protégées** : elles restent sur la machine et ne partent jamais vers un gros modèle en ligne.

## Les postes

| Poste | Dans l'app | Ici | État |
| --- | --- | --- | --- |
| Compte rendu | `core/src/minutes/prompt.rs` (cœur Rust) | `notitia_train/tasks/minutes.py` | Données, entraînement |
| Réponse avec sources (RAG) | `RagAnswerEngine.kt` (`mobile/shared`) | `notitia_train/tasks/answer.py` | Données, entraînement |
| Transcription | `notitia-transcribe` sur la passerelle | à venir | Banc de mesure sur le jeu d'évaluation (T-91) |
| Recherche (vecteurs) | `notitia-embed` sur la passerelle | à venir | Distiller Qwen3-Embedding 8B dans un petit modèle |
| Ordre du jour | US-35, pas encore codé | à venir | Même base que le compte rendu |

Le prompt de chaque poste est recopié de l'app, au caractère près. L'atelier vit dans le repo de l'app, dans `training/` : les tests et `run check` comparent les deux et signalent le moindre écart : on n'entraîne jamais un modèle sur un prompt que l'app n'envoie plus.

Un poste décrit lui-même ses tests, ses erreurs et ses ciblages : la transcription s'ajoutera sans toucher à l'atelier ni au bulletin (voir [Ajouter un poste](#ajouter-un-poste)).

## Installation, une fois par machine

Prérequis :

- Windows 10 ou 11, ou Linux, et environ 15 Go libres.
- Sous Linux, `python3` et `python3-venv` (paquets du système).
- [Python 3.13](https://www.python.org/downloads/windows/) : à l'installation, coche « Add python.exe to PATH ».
- Sur un PC avec carte NVIDIA, un pilote récent, mis à jour avec l'app NVIDIA ou sur [nvidia.com/drivers](https://www.nvidia.com/drivers).

Étapes :

1. Récupère le repo de l'app (`git clone` du repo Notitia) : l'atelier est dans son dossier `training/`. Toutes les commandes se lancent depuis ce dossier.
2. Sous Windows, double-clique sur **`install.bat`** ; sous Linux, lance `./install.sh`. Il détecte la carte graphique, installe PyTorch dans la bonne version, crée le fichier `.env` et vérifie l'installation.
3. Remplis `.env` :
   - `AI_API_KEY_TRAINING` : une clé [DeepInfra](https://deepinfra.com/dash/api_keys). C'est là que le kit appelle les gros modèles (voir [Les gros modèles](#les-gros-modèles)) ;
   - sinon, `AI_API_KEY` : une clé de la passerelle Notitia **dédiée à l'entraînement**, à demander à Alexandre. Sans elle, le kit reprend la clé de l'app si `MVP_Notitia` est cloné à côté du repo Notitia : elle est plafonnée à 3 $ par mois et à 60 appels par minute, et l'app la partage ;
   - facultatif, `HF_TOKEN` : ton jeton Hugging Face avec droit d'écriture ([créer un jeton](https://huggingface.co/settings/tokens)) ;
   - facultatif, `HF_REPO` : le dépôt privé de l'équipe, par exemple `notitia-eip/notitia-proto`.

   Sans Hugging Face, tout marche aussi : on se passe les points de sauvegarde par fichier.
4. Lance `run check` : tout doit être `[OK]`, sauf la carte NVIDIA sur un PC qui n'en a pas.

## Les données

### Comment un exemple est écrit

Les exemples sont inventés, mais leur bonne réponse est connue d'avance :

1. **Le code tire un plan au sort** : qui décide quoi, qui confie quelle tâche à qui, quelle échéance est dite (« jeudi », « dans deux semaines »), quels pièges traversent la réunion (une idée refusée, une tâche déjà faite, un « il faudrait » que personne ne prend). La date de chaque échéance est calculée par le code, pas devinée par un modèle.
2. **Le professeur écrit la réunion bloc par bloc**, un moment à la fois. Un bloc qui s'écarte de sa consigne est réécrit seul, et le code écrit lui-même l'ouverture et la fin : le professeur ne peut pas glisser un récapitulatif plein de nouvelles promesses.
3. **Deux modèles relisent la réunion sans le plan**, avec le prompt de l'app. L'exemple n'est sûr que s'ils y retrouvent ce que le plan dit. Sinon il est gardé « à relire » : un humain tranche.

Deux pièges viennent tout droit de l'app : elle ne sait pas qui parle, donc un « je m'en occupe » ne donne **aucun responsable** ; et elle attend une date `AAAA-MM-JJ`, que le modèle doit calculer à partir du jour de la réunion.

Les questions du poste Réponse se fabriquent sur les réunions déjà là : le code choisit les passages qui répondent et ceux qui font diversion, et retire parfois les bons pour que la bonne réponse soit de se taire.

Chaque lancement prend une **graine neuve** : il apporte toujours des exemples nouveaux. `--seed` reprend une génération interrompue.

### Les ciblages

Un ciblage tire des plans riches en un genre de moment.

| Ciblage (`--focus`) | Ce que contient chaque exemple | Corrige |
| --- | --- | --- |
| `dates` | 2 à 4 actions, toutes avec une échéance précise | Dates mal calculées |
| `floues` | 2 à 4 actions, échéance floue (« dès que possible ») ou absente | Dates inventées |
| `anonymes` | 2 à 4 actions prises par des volontaires sans prénom | Responsables faux |
| `decisions` | 2 ou 3 décisions | Décisions oubliées |
| `vide` | Ni décision ni action, seulement des pièges | Actions ou décisions inventées |
| `pieges:<type>` | Le piège de ce type, plus un autre : `proposition_refusee`, `decision_reportee`, `deja_fait`, `souhait_sans_volontaire`, `absent_cite`, `date_passee` | Le piège pris pour vrai |
| `muettes` (questions) | Des passages qui ne répondent pas : il faut se taire | A répondu au lieu de se taire |
| `deux_sources` (questions) | Une réponse qui tient dans deux passages | Source oubliée |

Sans ciblage, le tirage est le même qu'avant : les anciens exemples restent reproductibles.

### Pour l'entraînement ou pour le test

Par défaut, un exemple va d'un côté ou de l'autre selon son identifiant (10 % pour le test) : toute l'équipe a le même jeu de test. Une question suit toujours le côté de sa réunion, pour qu'aucune ligne d'une réunion de test ne soit apprise.

« Pour le test seulement » (`--for-test`) garde les nouveaux exemples hors de l'entraînement : c'est ainsi qu'on donne plus de cas aux tests qui en manquent. Pour les questions, seules les réunions du côté test servent alors.

### Les cas écrits à la main

`data/<poste>/cases.jsonl` réunit des cas que le générateur fabrique mal. Ils ne sont jamais appris, et servent au test :

- **Compte rendu :** une réunion où rien n'est décidé ni promis ; une réunion pleine de mots anglais, au résumé attendu en français ; trois volontaires sans prénom ; une échéance floue et une précise ; une idée refusée puis une vraie décision ; une absente citée deux fois.
- **Réponse avec sources :** deux passages qui se contredisent sur une date ; une réponse en deux passages ; le mot de la question présent mais pas la réponse ; un responsable jamais nommé.

### Ajouter des exemples venus d'ailleurs

- **Sans référence**, l'exemple attend : `run label` la fait écrire par deux modèles, sûre quand ils s'accordent.

Chaque exemple porte son origine : `synthetic` (inventé), `team` (écrit ou corrigé par l'équipe), `public` (corpus, avec sa licence) ou `consented` (vraie réunion, avec la référence de l'accord écrit). Une vraie réunion est rangée dans `data/private/`, hors de Git. **Elle ne part jamais vers un gros modèle** : ni pour écrire des questions, ni pour l'étiqueter. Sa référence s'écrit à la main.

## Les gros modèles

Deux gros modèles servent partout, sous les noms du kit :

| Nom | Modèle | Rôle |
| --- | --- | --- |
| `notitia-smart` | DeepSeek V4 Flash | Professeur : écrit les réunions et les questions ; relecteur ; modèle de repère |
| `notitia-fast` | Mistral Small 3.2 24B | Relecteur ; modèle de repère |

Avec `AI_API_KEY_TRAINING` dans `.env`, ils sont appelés chez **DeepInfra** (la correspondance est dans `TRAINING_MODELS`, `notitia_train/config.py`). Sans cette clé, le kit passe par la passerelle Notitia.

Le kit attend quand la clé a trop servi dans la minute, et s'arrête proprement quand le crédit est épuisé.

## Les commandes

Toutes se lancent dans un terminal ouvert dans le dossier `training/` (`.\run` dans PowerShell, `./run.sh` sous Linux).

| Commande | Ce qu'elle fait | Où la lancer |
| --- | --- | --- |
| `run check` | Vérifie le GPU, les librairies, l'accès aux gros modèles, les prompts de l'app et les données | Partout |
| `run generate --task minutes --n 300` | Fait écrire 300 nouvelles réunions et leur compte rendu | Partout |
| `run generate --task answer --n 300` | Fait écrire 300 questions sur les réunions déjà là | Partout |
| `run generate --task minutes --n 50 --focus dates` | Des exemples riches en un genre de moment (voir [Les ciblages](#les-ciblages)) | Partout |
| `run generate --task minutes --n 20 --for-test` | Des exemples gardés pour le test seulement, jamais appris | Partout |
| `run label --task minutes` | Fait écrire la référence des exemples ajoutés sans elle | Partout |
| `run train --smoke` | Teste toute la chaîne avec un petit modèle et 3 étapes | Partout, même sans GPU |
| `run train` | Entraîne le module LoRA ; un point de sauvegarde part sur Hugging Face toutes les 25 étapes | PC avec RTX |
| `run train --resume` | Reprend au point de sauvegarde le plus avancé, le tien ou celui d'un collègue | PC avec RTX |
| `run pack` / `run unpack` | Passe un point de sauvegarde à un collègue par fichier, sans Hugging Face | Partout |

Chaque commande accepte `--help`.

## La recette

Les réglages sont dans une recette, `configs/prototype.toml` par défaut ; `--config` en choisit une autre.

| Section | Ce qu'elle règle |
| --- | --- |
| `[run]` | Le nom de l'entraînement et les postes appris |
| `[model]` | Le modèle de base et la longueur maximale d'un exemple |
| `[lora]`, `[train]` | Le rang du module, les passages, le taux d'apprentissage, la fréquence des sauvegardes |
| `[data]` | La part gardée pour le test (10 %) |
| `[smoke]` | Le petit modèle du test rapide |
| `[teacher]` | Le professeur et le relecteur |

## Reprendre l'entraînement d'un collègue

Un point de sauvegarde est enregistré toutes les 25 étapes. Il contient le module LoRA, l'état de l'optimiseur et l'étape atteinte. Dans tous les cas, commence par `git pull` : même code, mêmes réglages, mêmes données.

**Avec Hugging Face** (automatique) : chaque point de sauvegarde part sur le dépôt privé. Sur l'autre machine, `run train --resume` le télécharge et repart de cette étape.

**Sans Hugging Face** (par fichier) :

1. Celui qui a entraîné lance `run pack` : il obtient un `.zip` dans `outputs/` (environ 100 à 300 Mo).
2. Il l'envoie par Drive ou WeTransfer.
3. Le collègue lance `run unpack <fichier.zip>`, puis `run train --resume`.

**Une seule personne entraîne à la fois sur un même entraînement**, sinon les points de sauvegarde s'écrasent. Pour tester une autre idée, crée une autre recette (et change le dépôt Hugging Face).

## Ce qui va où

| Quoi | Où | Pourquoi |
| --- | --- | --- |
| Code, recettes, exemples inventés et cas écrits à la main (`data/<poste>/*.jsonl`) | Le repo Notitia, dossier `training/` | Petits fichiers texte, identiques pour tous |
| Points de sauvegarde et modules LoRA | Dépôt Hugging Face privé | Trop gros pour GitHub, faits pour reprendre un entraînement |
| Vraies réunions enregistrées | `data/private/`, **jamais dans Git, sur Hugging Face ni chez un gros modèle** | Données personnelles : stockage chez OVHcloud en France, avec l'accord des participants |
| `.env` | Ta machine seulement | Contient tes clés |

## Ordres de grandeur

- Une réunion écrite d'après son plan et relue par deux modèles coûte environ 0,001 $, soit 0,10 $ les 100 ; une question, dix fois moins. Le coût estimé s'affiche avant de lancer, le coût réel à la fin.
- Au 30 novembre : 137 réunions sûres (dont 33 pour le test) et 139 questions sûres (dont 17 pour le test), plus 10 cas écrits à la main.
- Le test rapide prend une à deux minutes sur un processeur, une fois les modèles téléchargés.

## Limites du prototype

- 8 Go de mémoire GPU : les réunions inventées font de 300 à 1 000 mots. Une réunion réelle d'une heure demande la L40S 48 Go louée chez OVHcloud, et un compte rendu par tranches (US-36).
- Données inventées seulement : le modèle apprend ce que le professeur sait écrire. Les vraies réunions viendront plus tard, avec accord écrit et noms masqués.
- Qwen3-1.7B ne lit que du texte. Gemma 4 E2B et Qwen3.5 sont les candidats suivants : il suffit de changer le modèle de base dans la recette.

## Ajouter un poste

Un poste est un module de `notitia_train/tasks/` :

- **Ce que l'app envoie et lit :** le prompt de l'app et le fichier, Kotlin ou Rust, d'où il vient, ce que l'app envoie (`user_prompt`) et lit (`score` s'appuie sur le même découpage que l'app).
- **Ses exemples :** comment les inventer (`make_example`), ses ciblages (`FOCUS`) et leur coût (`COST_PER_EXAMPLE`).
- **Ses mesures :** `METRICS` et `summarize` pour la note, `CHECKS` pour les tests de comportement (voir `tasks/checks.py`), `CATEGORIES` et `categories` pour les erreurs par type, et `CATEGORY_FOCUS` pour le ciblage qui corrige chacune.

Le reste de l'atelier n'a rien à savoir du poste : il lit tout cela. Ajoute-le à `TASKS` dans `tasks/__init__.py`, écris ses trois exemples dans `data/<poste>/sample.jsonl` et quelques cas difficiles dans `data/<poste>/cases.jsonl` : les tests vérifient le reste.

## Dépannage

| Message | Solution |
| --- | --- |
| `CUDA out of memory` | Ferme le navigateur et les jeux, branche le portable sur secteur, ou baisse la longueur maximale à 2048 dans la recette |
| `Le pilote NVIDIA gère CUDA 12.x` | Mets à jour le pilote NVIDIA, puis relance l'installation (`install.bat` ou `./install.sh`) |
| `HTTP 401` ou `403` sur Hugging Face | Le jeton n'a pas le droit d'écriture, ou tu n'es pas membre de l'organisation |
| `HTTP 400` sur la passerelle | Le budget de la clé est épuisé : demande à Alexandre de le relever, ou passe par DeepInfra |
| `HTTP 429` | Trop d'appels à la minute pour cette clé : baisse `--workers` |
| `Passerelle injoignable` | Le réseau coupe la connexion à la passerelle : mets une clé DeepInfra dans `AI_API_KEY_TRAINING`, le kit passe alors par là |
| Hugging Face lent ou injoignable | Un modèle déjà téléchargé se charge sans réseau ; pour le premier téléchargement, garde le VPN allumé jusqu'au bout |
| La première commande met plusieurs minutes à démarrer | Windows analyse les fichiers tout juste installés ; ça n'arrive qu'une fois |
| `prompt : l'app a changé son prompt` dans `run check` | Recopie le nouveau prompt dans le module du poste, puis refais écrire ou vérifie ses exemples |

Les tests du kit, depuis `training/` : `.venv\Scripts\python -X utf8 -m unittest discover -s tests -t .` (sous Linux : `.venv/bin/python`).

