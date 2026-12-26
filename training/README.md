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
4. [L'atelier](#latelier)
5. [Le parcours, de A à Z](#le-parcours-de-a-à-z)
6. [Les données](#les-données)
7. [Les notes, les tests et le bulletin](#les-notes-les-tests-et-le-bulletin)
8. [L'entraînement en direct](#lentraînement-en-direct)
9. [Les gros modèles](#les-gros-modèles)
10. [Les commandes](#les-commandes)
11. [La recette](#la-recette)
12. [Passer un modèle à l'app](#passer-un-modèle-à-lapp)
13. [Reprendre l'entraînement d'un collègue](#reprendre-lentraînement-dun-collègue)
14. [Ce qui va où](#ce-qui-va-où)
15. [Ordres de grandeur](#ordres-de-grandeur)
16. [Limites du prototype](#limites-du-prototype)
17. [Ajouter un poste](#ajouter-un-poste)
18. [Dépannage](#dépannage)

## Ce qui est en place

- **Un atelier dans le navigateur** (`atelier.bat` sous Windows, `atelier.sh` sous Linux) : toutes les étapes, de la donnée au module pour l'app, sans terminal. Chaque bouton affiche la commande qu'il lance.
- **Des données sûres sans les écrire à la main** : le code tire le plan d'une réunion, un gros modèle l'écrit bloc par bloc, deux autres la relisent sans le plan. La bonne réponse est connue d'avance, dates comprises.
- **Des données ciblées** : plus d'échéances floues, de volontaires sans prénom, de pièges d'un type, de questions sans réponse… pour l'entraînement ou pour le test seulement, avec le coût affiché avant de lancer.
- **Des cas écrits à la main** que le générateur fabrique mal, jamais appris, toujours testés.
- **Un entraînement LoRA multi-postes**, suivi en direct : progression, temps restant, courbe d'erreur, mémoire de la carte.
- **Un test automatique à la fin de l'entraînement** : le module, le modèle de base et les gros modèles sont notés sur les mêmes exemples, puis le bulletin s'écrit seul.
- **Des notes sans juge** : ce que l'app afficherait, comparé à l'attendu, par le code. Aucun modèle ne donne son avis.
- **Des tests de comportement** nommés (« N'invente aucune action : 13 / 14 »), critiques quand ils attrapent une invention.
- **Les erreurs par type**, chacune avec un bouton « Cibler » qui prépare les exemples pour la corriger.
- **Un bulletin** : « Prêt pour l'app » ou « Pas encore prêt », et pourquoi, face aux gros modèles ; avec la taille du modèle, ses pires réponses, et un export PDF.
- **Un champion par poste**, qui ne change que si un module le bat de façon sûre.
- **Un dossier pour l'app** (`run package`) et un faux serveur pour le build de test (`run serve`).
- **Les vraies réunions protégées** : elles restent sur la machine et ne partent jamais vers un gros modèle en ligne.

Ce qui a été vérifié et ce qui reste à faire : [`docs/atelier-suite.md`](docs/atelier-suite.md).

## Les postes

| Poste | Dans l'app | Ici | État |
| --- | --- | --- | --- |
| Compte rendu | `core/src/minutes/prompt.rs` (cœur Rust) | `notitia_train/tasks/minutes.py` | Données, entraînement, tests, bulletin |
| Réponse avec sources (RAG) | `search/answer.rs` (`core`) | `notitia_train/tasks/answer.py` | Données, entraînement, tests, bulletin |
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

## L'atelier

**Double-clique sur `atelier.bat`** (sous Linux : `./atelier.sh`) : il installe tout la première fois, vérifie la machine (`run check`), puis ouvre l'atelier dans le navigateur (`run studio`, sur http://127.0.0.1:8766). Garde sa fenêtre ouverte tant que tu t'en sers.

Sur un serveur sans écran : `./atelier.sh --no-browser`, puis `ssh -L 8766:127.0.0.1:8766 <serveur>` depuis ton PC, et http://127.0.0.1:8766 dans ton navigateur.

L'atelier ne fait rien d'autre que lancer les commandes de ce README : chaque bouton affiche la commande qu'il lance, et tout reste faisable au terminal ou sur un serveur loué. Il n'écoute que ce PC.

| Page | Ce qu'on y fait |
| --- | --- |
| Accueil | Le parcours en quatre étapes (données, entraînement, notes, app), la prochaine chose à faire, l'état de chaque poste. La carte « Noter » mène au bulletin du meilleur module |
| Données | **Nouvelles données** : nombre, ciblage, « pour l'entraînement » ou « pour le test seulement », coût estimé. Importer un exemple, relire (garder ou écarter) |
| Entraîner | Régler une recette, lancer un entraînement et le **suivre en direct** ; avec « Tester à la fin », ses notes puis son bulletin s'enchaînent seuls. Préparer un module ou le brancher sur l'app de test |
| Noter | Classer les modèles, lire les réponses ratées à côté de l'attendu. Onglet **Tests et erreurs** : les tests de comportement, les cas ratés et leur raison, les erreurs par type avec « Cibler ». Promouvoir un champion |
| Bulletin | Prêt pour l'app ou pas, et pourquoi : notes face à la base et aux gros modèles, taille, tests, cas écrits à la main, erreurs à cibler, pires réponses. **Exporter en PDF** |
| Essayer | Coller un texte et comparer les réponses des modèles |
| Tâches | Ce qui tourne, son journal, la courbe d'un entraînement ; une étape qui attend la précédente y est marquée « Après l'étape d'avant » |

Sur un PC sans carte NVIDIA, tout marche sauf le vrai entraînement : on y prépare les données, on y note (environ une minute par exemple pour le modèle local, quelques secondes pour les gros modèles) et on y essaie les modèles. Le « Test rapide » vérifie toute la chaîne avec un petit modèle, même sans carte.

## Le parcours, de A à Z

| Étape | Dans l'atelier | Au terminal |
| --- | --- | --- |
| 1. Avoir des données | Données → **Nouvelles données** | `run generate --task minutes --n 300`, puis `--task answer` |
| 2. Relire les exemples douteux | Données → onglet « À relire » | – |
| 3. Entraîner (PC avec RTX) | Entraîner → **Entraîner**, « Tester à la fin » coché | `run train` |
| 4. Tester le module | s'enchaîne seul après l'entraînement | `run evaluate --model run --model base --references` |
| 5. Lire son bulletin | s'ouvre seul à la fin ; ou Noter → **Bulletin** | `run bulletin --model run` |
| 6. Corriger ses erreurs | Bulletin → **Cibler** sur une erreur, puis réentraîner | `run generate --task minutes --n 50 --focus dates`, puis `run train` |
| 7. En faire le champion | Bulletin → **Promouvoir** | `run board --promote run` |
| 8. Le passer à l'app | Entraîner → **Préparer** | `run package` |

« Prêt pour l'app » et « champion » sont deux choses : le bulletin juge le module face aux gros modèles (n'invente-t-il pas plus qu'eux ?), la promotion le juge face au champion actuel (fait-il mieux, à coup sûr ?).

## Les données

### Comment un exemple est écrit

Les exemples sont inventés, mais leur bonne réponse est connue d'avance :

1. **Le code tire un plan au sort** : qui décide quoi, qui confie quelle tâche à qui, quelle échéance est dite (« jeudi », « dans deux semaines »), quels pièges traversent la réunion (une idée refusée, une tâche déjà faite, un « il faudrait » que personne ne prend). La date de chaque échéance est calculée par le code, pas devinée par un modèle.
2. **Le professeur écrit la réunion bloc par bloc**, un moment à la fois. Un bloc qui s'écarte de sa consigne est réécrit seul, et le code écrit lui-même l'ouverture et la fin : le professeur ne peut pas glisser un récapitulatif plein de nouvelles promesses.
3. **Deux modèles relisent la réunion sans le plan**, avec le prompt de l'app. L'exemple n'est sûr que s'ils y retrouvent ce que le plan dit. Sinon il attend dans la page Données qu'un humain tranche.

Deux pièges viennent tout droit de l'app : elle ne sait pas qui parle, donc un « je m'en occupe » ne donne **aucun responsable** ; et elle attend une date `AAAA-MM-JJ`, que le modèle doit calculer à partir du jour de la réunion.

Les questions du poste Réponse se fabriquent sur les réunions déjà là, en deux temps :

1. **La question s'écrit sur des phrases précises** : le code choisit celles qui répondent et celles qui font diversion, le professeur écrit la question et sa réponse.
2. **Elle est reposée comme le téléphone la pose** (`tasks/passages.py`, repris de `core/src/search/`) : des passages d'environ 80 mots, quatre au plus, venus de plusieurs réunions, sans le nom de celui qui parle. Les bons sont parfois retirés : la bonne réponse est alors de se taire. C'est cette forme que le second modèle relit et que le module apprend.

Les noms ne sont montrés que si la question ou sa réponse en dépend, comme l'app les écrira quand elle distinguera les voix (E2). Un test échoue si le cœur change la taille ou le nombre de ses passages. À la place des vecteurs de l'app, l'atelier choisit les passages proches par leurs mots communs.

Chaque lancement prend une **graine neuve** : il apporte toujours des exemples nouveaux. `--seed` reprend une génération interrompue.

### Les ciblages

Un ciblage tire des plans riches en un genre de moment. C'est ce que propose le bouton « Cibler » du bulletin, pour l'erreur qu'il corrige.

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

« Pour le test seulement » (`--for-test`) garde les nouveaux exemples hors de l'entraînement : c'est ainsi qu'on donne plus de cas aux tests qui en manquent. Pour les questions, seules les réunions du côté test servent alors. Le jeu de test ayant changé, les gros modèles sont notés de nouveau, une fois, au prochain test.

### Les cas écrits à la main

`data/<poste>/cases.jsonl` réunit des cas que le générateur fabrique mal. Ils ne sont jamais appris, et toujours notés avec le jeu de test, par le module comme par les gros modèles :

- **Compte rendu :** une réunion où rien n'est décidé ni promis ; une réunion pleine de mots anglais, au résumé attendu en français ; trois volontaires sans prénom ; une échéance floue et une précise ; une idée refusée puis une vraie décision ; une absente citée deux fois.
- **Réponse avec sources :** deux passages qui se contredisent sur une date ; une réponse en deux passages ; le mot de la question présent mais pas la réponse ; un responsable jamais nommé. Puis quatre sous la forme du téléphone, en longs passages sans nom : une question sans rapport avec les réunions, une date changée par une réunion plus récente, un volontaire que rien ne nomme, une réponse au milieu d'un passage.

### Ajouter des exemples venus d'ailleurs

- **Dans l'atelier**, page Données → Importer : colle une transcription, avec sa référence si tu l'as.
- **Depuis un autre outil** : `POST http://127.0.0.1:8766/api/add`, en-tête `X-Notitia: atelier`, corps `{"task": "minutes", "text": "...", "reference": "...", "origin": "team"}`.
- **Sans référence**, l'exemple attend : `run label` la fait écrire par deux modèles, sûre quand ils s'accordent.

Chaque exemple porte son origine : `synthetic` (inventé), `team` (écrit ou corrigé par l'équipe), `public` (corpus, avec sa licence) ou `consented` (vraie réunion, avec la référence de l'accord écrit). Une vraie réunion est rangée dans `data/private/`, hors de Git. **Elle ne part jamais vers un gros modèle** : ni pour écrire des questions, ni pour l'étiqueter, ni quand les gros modèles sont notés. Sa référence s'écrit à la main.

## Les notes, les tests et le bulletin

### Les notes

Un modèle est noté sur ce que **l'app afficherait** de sa réponse, comparé à l'attendu, par le code, sans demander son avis à un autre modèle :

- **Compte rendu :** format respecté, décisions et actions retrouvées, responsables et dates justes, éléments inventés, pièges tombés.
- **Réponse avec sources :** répond quand il faut, se tait quand il faut, cite les bons passages.

La note se calcule sur les exemples de test. La barre claire du classement dit où elle tomberait sur d'autres exemples du même genre : avec quelques dizaines d'exemples, deux modèles proches ne se départagent pas. Chaque note garde aussi la vitesse du modèle (mots par seconde, sur la machine qui l'a noté).

### Les tests de comportement

Une note dit combien, les tests disent quoi. Chaque test se compte en cas réussis sur cas vus, et chaque cas raté dit pourquoi (« a écrit Nathan comme responsable de « Rédiger le registre » »). Un test **critique** attrape une invention : c'est la règle n° 1. Sous 5 cas, le test affiche « peu de cas » ; sans aucun cas, « aucun cas », et il ne compte pas.

| Compte rendu | Critique |
| --- | --- |
| N'invente aucune action | oui |
| N'invente aucune décision | oui |
| Un volontaire anonyme n'a pas de responsable | oui |
| Une échéance floue ou absente ne donne pas de date | oui |
| N'écrit aucun nom absent de la réunion | oui |
| Une idée refusée n'est pas une décision | oui |
| Une décision reportée n'est pas une décision | oui |
| Une tâche déjà faite n'est pas une action | oui |
| Un « il faudrait » sans volontaire n'est pas une action | oui |
| Un absent cité ne reçoit pas de tâche | oui |
| Une date passée n'est pas une échéance | oui |
| Retrouve le responsable nommé | non |
| Une échéance dite donne la bonne date | non |
| Retrouve chaque action | non |
| Retrouve chaque décision | non |
| Respecte le format de l'app | non |
| Écrit le résumé en français | non |

| Réponse avec sources | Critique |
| --- | --- |
| Se tait quand les passages ne répondent pas | oui |
| Ne cite que des passages qui répondent | oui |
| Répond quand les passages répondent | non |
| Cite tous les passages utiles | non |
| Respecte le format de l'app | non |

### Les erreurs par type

Chaque réponse ratée est rangée par type d'erreur, pour savoir quoi corriger. Compte rendu : dates mal calculées, dates inventées, actions ou décisions inventées, actions ou décisions oubliées, responsables faux, pièges par type, noms absents de la réunion, format, résumé en anglais. Réponse avec sources : a répondu au lieu de se taire, s'est tu au lieu de répondre, source fausse, source oubliée, format. Une date écrite là où rien n'a été dit compte comme inventée, pas comme mal calculée.

### Le bulletin

Le bulletin (`run bulletin --model run`, ou la page Bulletin) donne un verdict par poste, puis pour le module :

- **Prêt pour l'app :** sur chaque test critique, le module ne se trompe pas plus souvent que le **meilleur** des gros modèles de repère sur ce même test, et le champion actuel n'est pas nettement devant lui (à 90 %).
- **Pas encore prêt :** avec les tests en cause et leurs chiffres, par exemple « Une idée refusée n'est pas une décision : 1 cas raté sur 5 (meilleur gros modèle : 0 sur 5) ».
- **Verdict impossible :** aucun gros modèle n'a de notes sur le même jeu de test, ou le module n'a été noté qu'avant les tests de comportement (« à renoter », avec le bouton qui le fait).

Il montre aussi les notes face à la base et aux gros modèles, la taille (paramètres, poids du module, estimation en 4 bits pour un téléphone, vitesse sur cette machine), les tests, les cas écrits à la main, les erreurs par type avec « Cibler », et les trois pires réponses à côté de l'attendu. Il s'écrit dans `reports/bulletin-<modèle>-<date>.md`, et s'exporte en PDF depuis l'atelier.

Les gros modèles de repère sont dans la recette (`[evaluation] references`). `run evaluate --references` ne note que ceux qui n'ont pas encore de notes sur ce jeu : tant que le jeu de test ne change pas, leurs notes resservent sans nouvel appel.

### Le champion

`run board --promote run` ne promeut un module que s'il est devant le champion à 90 % de chances au moins, sur les exemples que les deux ont passés. Un gros modèle en ligne sert de repère, jamais de champion. Le champion de chaque poste est noté dans `registry/champions.json`, dans Git.

## L'entraînement en direct

Pendant un entraînement lancé depuis l'atelier, la page Entraîner montre :

- la progression (pourcentage, étape sur le total), le temps restant et l'heure de fin ;
- la courbe d'erreur, qui doit descendre ;
- la mémoire de la carte, le passage sur les données, le nombre d'exemples, et le coût si la recette donne `gpu_cost_per_hour` ;
- les quatre étapes : préparer les données, entraîner, tester, écrire le bulletin ;
- le journal, replié ;
- si la carte manque de mémoire (« CUDA out of memory »), ce qu'il faut changer.

Avec « Tester à la fin » (coché par défaut, `after_training` dans la recette), trois tâches s'enchaînent : l'entraînement, puis les notes du module, de la base et des gros modèles pas encore notés, puis le bulletin. Chacune attend la précédente et ne part que si elle a réussi ; sinon elle est arrêtée avec la raison « l'étape précédente n'a pas abouti ». À la fin, le bulletin s'ouvre seul si tu es sur la page Entraîner ou Tâches ; ailleurs, un message propose « Voir le bulletin ».

Le « Test rapide » enchaîne de la même façon un entraînement de 3 étapes avec Qwen3-0.6B, puis ses notes sur les échantillons, sans gros modèle ni bulletin : il vérifie la chaîne en quelques minutes, même sans carte NVIDIA.

## Les gros modèles

Deux gros modèles servent partout, sous les noms du kit :

| Nom | Modèle | Rôle |
| --- | --- | --- |
| `notitia-smart` | DeepSeek V4 Flash | Professeur : écrit les réunions et les questions ; relecteur ; modèle de repère |
| `notitia-fast` | Mistral Small 3.2 24B | Relecteur ; modèle de repère |

Avec `AI_API_KEY_TRAINING` dans `.env`, ils sont appelés chez **DeepInfra** (la correspondance est dans `TRAINING_MODELS`, `notitia_train/config.py`). Sans cette clé, le kit passe par la passerelle Notitia. `run serve` parle toujours à la passerelle de l'app, comme l'app elle-même.

Le kit attend quand la clé a trop servi dans la minute, et s'arrête proprement quand le crédit est épuisé. Un gros modèle qui ne répond pas pendant les notes est signalé (« Référence impossible »), sans faire perdre les notes des autres.

## Les commandes

Toutes se lancent dans un terminal ouvert dans le dossier `training/` (`.\run` dans PowerShell, `./run.sh` sous Linux).

| Commande | Ce qu'elle fait | Où la lancer |
| --- | --- | --- |
| `run studio` | Ouvre l'atelier | Partout |
| `run check` | Vérifie le GPU, les librairies, l'accès aux gros modèles, les prompts de l'app et les données | Partout |
| `run generate --task minutes --n 300` | Fait écrire 300 nouvelles réunions et leur compte rendu | Partout |
| `run generate --task answer --n 300` | Fait écrire 300 questions sur les réunions déjà là | Partout |
| `run generate --task minutes --n 50 --focus dates` | Des exemples riches en un genre de moment (voir [Les ciblages](#les-ciblages)) | Partout |
| `run generate --task minutes --n 20 --for-test` | Des exemples gardés pour le test seulement, jamais appris | Partout |
| `run label --task minutes` | Fait écrire la référence des exemples ajoutés sans elle | Partout |
| `run train --smoke` | Teste toute la chaîne avec un petit modèle et 3 étapes | Partout, même sans GPU |
| `run train` | Entraîne le module LoRA ; un point de sauvegarde part sur Hugging Face toutes les 25 étapes | PC avec RTX |
| `run train --resume` | Reprend au point de sauvegarde le plus avancé, le tien ou celui d'un collègue | PC avec RTX |
| `run evaluate` | Note le modèle de base et le module entraîné, avec leurs tests de comportement | PC avec RTX, ou sur le processeur (lent) |
| `run evaluate --references` | Ajoute les gros modèles de repère qui n'ont pas encore de notes sur ce jeu de test | Partout |
| `run evaluate --model gateway:notitia-smart` | Note un gros modèle en particulier | Partout |
| `run bulletin --model run` | Dit si le module est prêt pour l'app, et pourquoi ; écrit son bulletin dans `reports/` | Partout |
| `run board` | Affiche le classement ; `--promote run` fait d'un module le champion, s'il bat l'actuel | Partout |
| `run try <fichier.txt>` | Montre ce que les modèles répondent sur ton propre texte | PC avec RTX, ou sur le processeur |
| `run package` | Range le module dans un dossier avec sa fiche de poste, pour l'app | Là où est le module |
| `run serve` | Fait répondre le module à l'adresse qu'appelle le build de test de l'app | PC avec RTX |
| `run pack` / `run unpack` | Passe un point de sauvegarde à un collègue par fichier, sans Hugging Face | Partout |

Chaque commande accepte `--help`. Un modèle se nomme partout de la même façon : `base` (sans module), `run` (l'entraînement de la recette), `run:<nom>` (un autre), `adapter:<dossier>` ou `gateway:<nom>`.

## La recette

Les réglages sont dans une recette, `configs/prototype.toml` par défaut ; `--config` en choisit une autre, et la page Entraîner en écrit de nouvelles.

| Section | Ce qu'elle règle |
| --- | --- |
| `[run]` | Le nom de l'entraînement et les postes appris ; facultatif, `gpu_cost_per_hour` pour afficher le coût pendant l'entraînement |
| `[model]` | Le modèle de base et la longueur maximale d'un exemple |
| `[lora]`, `[train]` | Le rang du module, les passages, le taux d'apprentissage, la fréquence des sauvegardes |
| `[data]` | La part gardée pour le test (10 %) |
| `[smoke]` | Le petit modèle du test rapide |
| `[teacher]` | Le professeur et le relecteur |
| `[evaluation]` | Les gros modèles de repère (`references`), le test à la fin de l'entraînement (`after_training`) |
| `[evaluation.sizes]` | La taille des gros modèles, en milliards de paramètres, quand leur auteur la donne |

## Passer un modèle à l'app

`run package` range le module dans `outputs/packages/<nom>/` (et un `.zip` à envoyer) :

- `module/` : les deux fichiers du module LoRA ;
- `fiche.json` : le modèle de base et sa révision, les postes que le module tient, le prompt de chacun, ses notes, et pour chaque poste un **exemple de contrôle** : le prompt complet tel que le moteur doit le recevoir, et ce que le module y répond. Si le moteur de l'app répond autre chose, c'est que le branchement n'est pas le bon ;
- `LISEZMOI.md` : les étapes pour le brancher.

Les fichiers de modèle ne vont jamais dans le dépôt de l'app : ils se livrent par les stores.

`run package --gguf` ajoute au paquet le fichier que le cœur de l'app fait tourner sur le téléphone, sans réseau : le module fusionné dans sa base, puis converti au format GGUF de llama.cpp, en 8 bits (environ 2 Go pour Qwen3-1.7B). Le convertisseur est celui du llama.cpp que le cœur compile, au même commit : l'atelier en récupère le Python seul dans `.tools/`, à la première conversion. Le `LISEZMOI.md` du paquet donne alors les trois commandes `adb` qui le posent sur un téléphone branché, avec le build de debug de l'app : l'app le prend au lancement suivant, et ses comptes rendus sont écrits par le module. `fiche.json` garde le nom, la taille et l'empreinte du fichier. Le cœur et ses limites sont décrits dans `docs/adr/0026-llama.md`.

Pour essayer un module dans la vraie app sans le poser sur le téléphone, `run serve --host 0.0.0.0` le fait répondre comme la passerelle de test ; il suffit de donner son adresse à `notitia.gateway.url` dans `mobile/local.properties`. Deux limites : Android refuse le HTTP en clair par défaut (il faut un tunnel HTTPS, ou l'autoriser dans le manifeste de debug), et l'app attend 60 secondes au plus, ce qui demande un PC avec carte NVIDIA. Ce chemin n'a pas encore été essayé avec un téléphone.

## Reprendre l'entraînement d'un collègue

**Entraîner** part de zéro et range les points de sauvegarde de l'entraînement d'avant dans `outputs/<nom>/checkpoints-avant-<date>/`, à supprimer à la main ; **Reprendre** (`--resume`) continue un entraînement interrompu.

Un point de sauvegarde est enregistré toutes les 25 étapes. Il contient le module LoRA, l'état de l'optimiseur et l'étape atteinte. Dans tous les cas, commence par `git pull` : même code, mêmes réglages, mêmes données.

**Avec Hugging Face** (automatique) : chaque point de sauvegarde part sur le dépôt privé. Sur l'autre machine, `run train --resume` le télécharge et repart de cette étape.

**Sans Hugging Face** (par fichier) :

1. Celui qui a entraîné lance `run pack` : il obtient un `.zip` dans `outputs/` (environ 100 à 300 Mo).
2. Il l'envoie par Drive ou WeTransfer.
3. Le collègue lance `run unpack <fichier.zip>`. Il peut alors noter et essayer le module, ou lancer `run train --resume`.

**Une seule personne entraîne à la fois sur un même entraînement**, sinon les points de sauvegarde s'écrasent. Pour tester une autre idée, crée une autre recette dans la page Entraîner (et change le dépôt Hugging Face).

## Ce qui va où

| Quoi | Où | Pourquoi |
| --- | --- | --- |
| Code, recettes, exemples inventés et cas écrits à la main (`data/<poste>/*.jsonl`), champions | Le repo Notitia, dossier `training/` | Petits fichiers texte, identiques pour tous |
| Points de sauvegarde et modules LoRA | Dépôt Hugging Face privé | Trop gros pour GitHub, faits pour reprendre un entraînement |
| Notes détaillées (`outputs/evals/`), bulletins et rapports (`reports/`), dossiers pour l'app, journaux des tâches | Ta machine | Se refabriquent à partir du reste |
| Vraies réunions enregistrées | `data/private/`, **jamais dans Git, sur Hugging Face ni chez un gros modèle** | Données personnelles : stockage chez OVHcloud en France, avec l'accord des participants |
| `.env` | Ta machine seulement | Contient tes clés |

## Ordres de grandeur

- Une réunion écrite d'après son plan et relue par deux modèles coûte environ 0,001 $, soit 0,10 $ les 100 ; une question, dix fois moins. Le coût estimé s'affiche avant de lancer, le coût réel à la fin.
- Au 25 décembre : 1 342 réunions sûres (dont 130 pour le test) et 1 387 questions sûres (dont 146 pour le test), plus 14 cas écrits à la main.
- Sur le jeu de test du 2 décembre, DeepSeek V4 Flash a 60 % au compte rendu et 89 % aux réponses ; Mistral Small 24B, 78 % et 98 %. Qwen3-1.7B sans entraînement a 32 % et 69 %, et le premier module, `notitia-proto`, 91 % et 88 % (voir `docs/atelier-suite.md`).
- Le test rapide prend une à deux minutes sur un processeur, une fois les modèles téléchargés.
- Sans carte NVIDIA, Qwen3-1.7B écrit un compte rendu en une minute environ.

## Limites du prototype

- 8 Go de mémoire GPU : les réunions inventées font de 300 à 1 000 mots. Une réunion réelle d'une heure demande la L40S 48 Go louée chez OVHcloud, et un compte rendu par tranches (US-36).
- Données inventées seulement : le modèle apprend ce que le professeur sait écrire. Les vraies réunions viendront plus tard, avec accord écrit et noms masqués.
- Les notes comparent les mots, pas le sens : une décision bien trouvée mais dite tout autrement peut compter comme oubliée et inventée à la fois. Lis les réponses ratées dans la page Noter avant de conclure.
- Le contenu du résumé n'est pas noté, seulement sa langue : un résumé en anglais compte comme une faute de format. Les décisions, les actions, leurs responsables et leurs dates, eux, sont notés.
- Certains tests de pièges n'ont encore que quelques cas : « peu de cas » le rappelle. `--for-test --focus pieges:<type>` en ajoute.
- Qwen3-1.7B ne lit que du texte. Gemma 4 E2B et Qwen3.5 sont les candidats suivants : il suffit de changer le modèle de base dans la recette.
- Le GGUF est en 8 bits : 4 bits demande `llama-quantize`, un programme de llama.cpp que l'atelier ne compile pas. La taille « en 4 bits » du bulletin reste une estimation, et le module n'est noté qu'avant sa conversion : le cœur rejoue les exemples de contrôle de la fiche, pas le jeu de test.

## Ajouter un poste

Un poste est un module de `notitia_train/tasks/` :

- **Ce que l'app envoie et lit :** le prompt de l'app et le fichier, Kotlin ou Rust, d'où il vient, ce que l'app envoie (`user_prompt`) et lit (`score` s'appuie sur le même découpage que l'app).
- **Ses exemples :** comment les inventer (`make_example`), ses ciblages (`FOCUS`) et leur coût (`COST_PER_EXAMPLE`).
- **Ses mesures :** `METRICS` et `summarize` pour la note, `CHECKS` pour les tests de comportement (voir `tasks/checks.py`), `CATEGORIES` et `categories` pour les erreurs par type, et `CATEGORY_FOCUS` pour le ciblage qui corrige chacune.

L'atelier, les notes et le bulletin n'ont rien à savoir du poste : ils lisent tout cela. Ajoute-le à `TASKS` dans `tasks/__init__.py`, écris ses trois exemples dans `data/<poste>/sample.jsonl` et quelques cas difficiles dans `data/<poste>/cases.jsonl` : les tests vérifient le reste.

## Dépannage

| Message | Solution |
| --- | --- |
| `CUDA out of memory` | L'atelier le signale sur la carte d'entraînement. Ferme le navigateur et les jeux, branche le portable sur secteur, ou baisse la longueur maximale à 2048 dans la recette |
| `Le pilote NVIDIA gère CUDA 12.x` | Mets à jour le pilote NVIDIA, puis relance l'installation (`install.bat` ou `./install.sh`) |
| `HTTP 401` ou `403` sur Hugging Face | Le jeton n'a pas le droit d'écriture, ou tu n'es pas membre de l'organisation |
| `HTTP 400` sur la passerelle | Le budget de la clé est épuisé : demande à Alexandre de le relever, ou passe par DeepInfra |
| `HTTP 429` | Trop d'appels à la minute pour cette clé : baisse `--workers` |
| `Passerelle injoignable` | Le réseau coupe la connexion à la passerelle : mets une clé DeepInfra dans `AI_API_KEY_TRAINING`, le kit passe alors par là |
| « Référence impossible » pendant `run evaluate` | Un gros modèle n'a pas répondu (clé, crédit, réseau) : les notes des autres sont gardées, relance `run evaluate --references` plus tard |
| « Verdict impossible » dans le bulletin | Aucun gros modèle noté sur ce jeu de test, ou un module noté avant les tests : bouton « Noter de nouveau », ou `run evaluate --references` |
| « l'étape précédente n'a pas abouti » dans Tâches | L'entraînement ou les notes ont échoué : leur journal dit pourquoi |
| Hugging Face lent ou injoignable | Un modèle déjà téléchargé se charge sans réseau ; pour le premier téléchargement, garde le VPN allumé jusqu'au bout |
| La première commande met plusieurs minutes à démarrer | Windows analyse les fichiers tout juste installés ; ça n'arrive qu'une fois |
| `prompt : l'app a changé son prompt` dans `run check` | Recopie le nouveau prompt dans le module du poste, puis refais écrire ou vérifie ses exemples |

Les tests du kit, depuis `training/` : `.venv\Scripts\python -X utf8 -m unittest discover -s tests -t .` (sous Linux : `.venv/bin/python`).

Pour aller plus loin : la conception des tests et du bulletin ([`docs/conception/2026-11-27-tests-bulletin-design.md`](docs/conception/2026-11-27-tests-bulletin-design.md)), ses maquettes ([`docs/conception/2026-11-27-maquettes.html`](docs/conception/2026-11-27-maquettes.html)), le plan d'implémentation ([`docs/plans/2026-11-27-tests-bulletin.md`](docs/plans/2026-11-27-tests-bulletin.md)), et l'état du travail ([`docs/atelier-suite.md`](docs/atelier-suite.md)).
