# ADR 0023 : l'index de recherche, un fichier scellé par réunion, nommé par ce dont il est fait

| | |
| --- | --- |
| Statut | Proposée le 15 décembre 2026, acceptée à la fusion de sa PR |
| Modifiée | Le 15 décembre 2026 par T-158 (#406) : la recherche par mots, les questions, leurs événements dans le pont et la mesure sur 300 réunions (décisions 12 à 22). Le 16 décembre 2026 par T-60 (#191) : le téléphone cherche par le cœur (décisions 23 à 27). Le même jour par T-160 (#410) : les mots proposés viennent des réunions de l'utilisateur (décisions 28 à 33) |
| Proposée par | Clément |
| Relue par | Alexandre pour le cœur |
| Tâche d'origine | T-157 (#405), première des trois tâches de T-60 (#191) |

## Contexte

L'onglet Recherche tourne en Kotlin, sur des exemples. Chaque question recalcule les vecteurs de tous les passages (#180), et l'ordinateur n'a aucune recherche. Les questions ont besoin d'un index que le cœur garde sur le disque. Il doit être construit une fois, refait seulement quand le texte ou le moteur change, chiffré et exclu des sauvegardes (règles produit 1 et 3).

Trois contraintes pèsent :
- **Aucun moteur d'embedding en release** avant T-105. En debug, la gateway en prête un.
- **Un seul fil de traitement**, qui fait un appel de moteur par pas (ADR 0012).
- **Un appel d'un moteur prêté par l'app ne se coupe pas** : il dure jusqu'au délai de la gateway, 60 s au plus.

## Décision

| # | Sujet | Décision |
| --- | --- | --- |
| 1 | Un fichier par réunion | `<id>.<empreinte>.search`, à côté de la réunion. Supprimer une réunion supprime sa recherche, et un fichier abîmé ne casse que lui |
| 2 | L'empreinte | 16 chiffres hexadécimaux du SHA-256 de cinq choses : le nom du moteur, la version du fichier, la version des passages, le tampon de la marque `recording` et les lignes retapées. Elle se calcule en mémoire, sans rien déchiffrer. Lister le dossier dit donc quelles réunions sont indexées : le dossier tient lieu de manifeste |
| 3 | Ce qui change l'empreinte | Tout chemin qui change le texte : une fenêtre entendue, une réécoute, une fusion du lien qui apporte d'autres lignes, une ligne retapée, un autre moteur. Le nom attendu change alors, et l'ancien fichier n'est plus lu. Aucun effacement n'est à faire sur chaque chemin, donc aucun ne peut être oublié |
| 4 | Ce qui ne la change pas | Le nom donné à un locuteur (le passage garde l'étiquette brute de la ligne), le titre, et ce que l'auteur d'une marque avait vu, qui change avec une synchronisation sans changer une ligne |
| 5 | Le sceau | `notitia search 1`, avec la marque `NTTSRCH1`. L'identifiant et l'empreinte entrent dans la donnée authentifiée : un fichier renommé ne s'ouvre pas. Il est écrit, vidé sur le disque puis renommé, comme une réunion. Le témoin est `core/tests/fixtures/search-sealed-v1.search` |
| 6 | Le contenu | La longueur de l'en-tête (4 octets), puis l'en-tête en JSON : `{"version":1,"engine","dimensions","passages":[{"atMs","speaker","text"}]}`. Viennent ensuite les vecteurs, ramenés à une longueur de 1, avec un octet signé par dimension (× 127). Un fichier dont les vecteurs ne tiennent pas exactement dans ses passages, ou qui dit plus de 4 096 dimensions, est refusé |
| 7 | Les passages | Le texte que l'utilisateur lit, retapé s'il l'a été. Les lignes qui ne disent rien sont écartées. Un passage fait environ 80 mots, sans jamais couper une ligne ni mêler deux locuteurs, et il part de sa première ligne |
| 8 | Le travail « indexer » | Le dernier de `next`. Il couvre les réunions gardées ici, enregistrées ici ou reçues, hors corbeille, transcrites en entier. Il n'est proposé qu'avec une clé et un moteur d'embedding, et seulement quand rien n'est enregistré : un appel prêté qu'on ne peut pas couper retiendrait le texte en direct |
| 9 | Par lots | 16 passages par appel, un appel par pas. Les vecteurs déjà faits restent sur le fil d'un pas à l'autre |
| 10 | Les vecteurs repris | Un passage dont le fichier d'avant, du même moteur, tient le texte reprend son vecteur. Retaper une ligne refait un passage, pas cent. Une réunion où rien n'a été dit reçoit un fichier sans passage, sans aucun appel |
| 11 | Le cycle de vie | `Store::remove` efface tous les `<id>.*.search`. Le lancement efface ceux dont la réunion est partie. Un nouveau fichier remplace les autres de la même réunion. L'écriture se fait sous le verrou des écritures, et seulement si la réunion est encore gardée. Le lien ne l'envoie jamais : son inventaire se fait par identifiants |
| 12 | Mots ou question | Le cœur classe le texte, et l'app n'envoie qu'une demande. C'est le classement de l'app Kotlin (`queryKind`), porté tel quel. Une fois le texte replié, c'est une question s'il finit par `?`, s'il commence par un mot interrogatif (`qui`, `que`, `quoi`, `quand`, `où`, `comment`, `pourquoi`, `combien`, `quel`, `quelle`, `quels`, `quelles`), par `est-ce` ou par `qu'`, ou s'il compte au moins 4 mots. Le reste, texte vide compris, est une recherche par mots |
| 13 | Le repliement | Un caractère pour un : les minuscules, les accents du français retirés, l'apostrophe courbe de la transcription rendue droite comme celle des claviers. Ce qui est trouvé dans le texte replié est donc à la même place dans le texte affiché. Une majuscule dont la minuscule prend deux caractères reste telle quelle |
| 14 | La recherche par mots | L'unité est la ligne, telle qu'elle s'affiche : retapée si elle l'a été. Une ligne est trouvée si chaque mot y figure. Toutes les réunions sont lues dans l'ordre de la liste, sur le fil de l'appelant, comme le tableau des actions, et sans index. Les exemples en font partie, ainsi que la réunion en cours de transcription. La corbeille est exclue. Au plus 20 lignes sont rendues par réunion, mais toutes sont comptées |
| 15 | Des morceaux plutôt que des positions | Une ligne trouvée se rend en morceaux, `said: [{text, hit}]`, chaque occurrence marquée, celles qui se touchent réunies. Kotlin et TypeScript comptent en UTF-16, Swift en graphèmes : une position se lirait autrement dans chaque app, un morceau est le même texte pour les trois |
| 16 | Une question en deux pas | Un appel de moteur par pas (ADR 0012). Le pas 1 fait le vecteur de la question seule (#180), puis ouvre l'un après l'autre les `.search` du moteur en place. Il garde les 4 passages les plus proches (produit des `i8`) et retire les derniers tant que la consigne ne tient pas dans la fenêtre du moteur. Le pas 2 envoie la consigne de `RagAnswerEngine`, portée telle quelle : `[n] <jour> (<jour de la semaine>), speaker <étiquette>: <texte>`. L'étiquette n'apparaît que si la ligne en a une. La réponse est lue comme `parseAnswer` |
| 17 | La question passe en tête | Elle passe avant tout travail sur les réunions, celle qu'on enregistre comprise : c'est l'utilisateur qui attend. `ask` arrête l'appel en cours, quel qu'il soit, et cet appel est refait après sans rien marquer : la fenêtre est réentendue, la tranche de compte rendu redemandée, le lot d'index refait. Chaque appel relit le signal une fois son arrêt inscrit. Une question posée entre le moment où le fil a choisi son travail et celui où l'appel part l'arrête donc quand même |
| 18 | Une question à la fois | La dernière remplace la précédente, sans rien en dire. `stopSearch` l'oublie, une recherche par mots aussi, et rien n'en est plus dit. `stopSearch` n'arrête qu'un appel de question, jamais le travail sur les réunions |
| 19 | `unavailable` | Dit tout de suite, sur le fil de l'appelant, sans clé, sans moteur d'embedding ou sans moteur de texte. Un moteur mis au repos pour le travail de fond est essayé quand même, puisque c'est l'utilisateur qui demande |
| 20 | `waiting` | Accompagne `nothing` : le nombre de réunions qui devraient avoir un index et n'en ont pas encore, en cours de transcription ou dont le fichier reste à faire. L'app peut dire « 3 réunions ne sont pas encore cherchables » plutôt que « Rien trouvé » (#157) |
| 21 | Un fichier qui ne s'ouvre plus | La question qui le trouve le retire des réunions indexées, et le fil le refait. Il ne compte plus comme indexé jusqu'au prochain lancement |
| 22 | Le pont | Deux demandes. `search` porte `{search, text}`. `search` est un nom court donné par l'app (1 à 64 caractères, sans caractère de contrôle), que le cœur rend sans le lire, et `text` fait au plus 1 000 caractères. `stopSearch` n'a pas de champ. Deux événements : `found`, et `answer`, qui porte l'état entier à chaque pas. Les états d'`answer` sont `looking`, `writing` (`sources`), `answered` (`parts`, `sources` renumérotées dans l'ordre des citations, `followUps`, 2 au plus), `nothing` (`waiting`), `failed` et `unavailable`. Une source est `{meeting, atMs, speaker?, text}`. Les exemples sont dans `core/tests/fixtures/bridge/search.json` |
| 23 | Une recherche à la fois, pour tout le processus | L'app numérote ses recherches dans sa session, jamais dans un écran. Un écran refait après une rotation suit donc la recherche en cours au lieu de la reposer, ce qui arrêterait et referait son pas. Un événement d'une recherche remplacée est jeté. Le même texte relancé pendant que le cœur y travaille n'est pas renvoyé |
| 24 | Une file à elle | L'app envoie `search` d'une file à elle, jamais de celle des autres appels : une recherche par mots, jusqu'à 1,2 s sur le Pixel, ne retarde pas un départ d'enregistrement. Elle attend que le cœur soit ouvert, puisqu'une recherche restaurée au lancement peut venir avant. Une recherche que le cœur ne prend pas, parce qu'il n'est pas ouvert ou refuse le texte, est dite échouée par l'app, sans entrer dans l'historique : l'app ne sait pas si c'étaient des mots ou une question. Le champ est borné aux 1 000 caractères que le cœur accepte |
| 25 | Un état inconnu se lit `failed` | Un état d'`answer` que l'app ne connaît pas ne laisse pas l'écran attendre une réponse qui ne viendra pas |
| 26 | Les suggestions suivent l'appareil | L'app ne propose une question que si une réponse est possible : une clé, un moteur d'embedding et un moteur de texte, la règle de la décision 19. Les mots qu'elle propose viennent du cœur (décisions 28 à 33), jamais des exemples |
| 27 | Le debug prête `gateway-embed` | Le modèle d'embedding de la gateway de l'équipe, distant, prêté en debug seulement. Aucune release ne prête de moteur d'embedding : tant que l'appareil n'a pas de modèle, une question y dit `unavailable` |
| 28 | Les mots proposés : ce qui est compté | Les réunions de l'utilisateur, enregistrées ici ou reçues, hors corbeille, celle qu'on transcrit comprise. Le texte compté est celui qu'il lit, retapé s'il l'a été, comme pour la recherche par mots : un mot proposé trouve toujours des lignes. Les exemples ne comptent jamais, puisque l'utilisateur ne les a pas dits. Sans réunion à lui, aucun mot n'est proposé (choix du 16 décembre) |
| 29 | Ce qu'est un mot | Une suite de lettres et de chiffres, coupée à tout le reste, trait d'union compris : « est-ce », « a-t-on » ou « peut-être » ne passent pas pour des mots. Une apostrophe entre deux lettres garde le mot entier (« aujourd'hui »), et l'élision de tête est retirée (« l'appli » compte pour « appli »). Un mot est écarté s'il porte un chiffre, s'il a moins de 4 lettres sans être un sigle en capitales (« RGPD » et « IA » restent), ou s'il est un des mots courants du français parlé de `core/src/search/common_words.txt`. Cette liste a été complétée en essayant la règle sur les 560 réunions synthétiques de `training/data/minutes/`, jusqu'à ce qu'aucune tournure comme « je m'en charge » ou « pas de souci » ne remonte. Le pluriel rejoint le singulier dès 5 lettres : « tests » compte pour « test » |
| 30 | Le classement | Une réunion pèse `0,5^(âge / 30 jours)` : moitié à un mois, un quart à deux. Dans chaque réunion qui le dit, un mot gagne ce poids × (1 + log10 du nombre de fois, plafonné à 9) : revenir d'une réunion à l'autre passe donc toujours devant la répétition dans une seule. À égalité, le mot le plus dit en tout passe devant, puis l'ordre des mots. Un mot dit une seule fois est écarté. Dès 8 réunions, un mot dit dans plus des trois quarts d'entre elles l'est aussi, parce qu'il ne trie rien : c'est souvent le nom du projet, qu'aucune liste ne connaît. Au plus 8 mots (choix du 16 décembre) |
| 31 | Le mot montré | Écrit comme l'utilisateur le lit, jamais replié. Parmi les graphies dites, la plus courte, donc le singulier, que la recherche trouve aussi dans le pluriel. Puis la plus dite, puis celle qui a le moins de capitales |
| 32 | Le pont | La demande `suggest`, sans champ, à laquelle le cœur répond sur le fil de l'appelant. L'événement `suggestions` porte `words`, le meilleur d'abord, vide si aucun mot ne passe. Les exemples sont dans `core/tests/fixtures/bridge/search.json` |
| 33 | Compter une fois, puis garder | Le cœur garde les mots du dernier compte avec ce dont il est fait : le jour, et chaque réunion comptée avec l'empreinte de son texte, celle de la décision 2 sans le moteur ni les versions. Calculer cette clé ne déchiffre rien. Si elle n'a pas changé, les mots d'avant sont rendus tels quels. Sinon, tout est recompté. Le seuil avait été fixé avant de mesurer : recompter à chaque demande si le compte restait sous 100 ms sur le Pixel. Il en prend 255 sur le Pixel, et 0,2 ms une fois gardé |

Les échecs :

| Cas | Ce qui se passe |
| --- | --- |
| Le moteur n'est pas disponible | Il attend la prochaine offre de l'app. Les vecteurs faits sont gardés |
| Le moteur rate le lot, dit `stopped` sans qu'on l'ait arrêté, ou rend des vecteurs faux (nombre, taille, valeur qui n'est pas un nombre, vecteur nul) | L'index de la réunion attend le prochain lancement, ou un autre texte. Aucune marque ne dit qu'une recherche a échoué, et redemander à chaque tour ferait un appel par tour à la gateway. Le reste du travail sur la réunion continue : un index raté ne retient ni sa transcription ni son compte rendu |
| Le fichier ne s'écrit pas | Pareil : l'index attend le prochain lancement, et le moteur n'est appelé qu'une fois |
| Le fichier de la réunion ne se lit pas | La réunion entière attend le prochain lancement, comme pour tout autre travail |
| La réunion est supprimée pendant l'appel | L'appel est arrêté, et rien n'est écrit |

Les échecs d'une question :

| Cas | Ce qui se passe |
| --- | --- |
| Le moteur rate, n'est pas disponible, dit `stopped` sans qu'on l'ait arrêté, ou rend un vecteur faux | `failed`, et l'utilisateur peut reposer la question. Un moteur indisponible est aussi mis au repos pour le travail de fond, jusqu'à la prochaine offre |
| Le moteur est retiré entre la demande et le pas | `unavailable`, dit par le fil |
| Aucun fichier à lire, ou la réponse ne cite aucun passage | `nothing`, avec `waiting`. Sans fichier, aucun moteur n'est appelé |
| L'appel est arrêté par une nouvelle question, `stopSearch` ou la fermeture | Rien n'est dit |
| Un pas panique | `failed`, et la question est oubliée |
| Une réunion est enregistrée | La question passe quand même. En debug, le texte en direct peut donc attendre jusqu'à deux appels prêtés, qu'on ne peut pas couper (60 s chacun au plus). L'index n'a pas ce droit (décision 8), mais une question est attendue par l'utilisateur, pas par le fond |

## Options écartées

| Option | Pourquoi non |
| --- | --- |
| Un seul index pour toutes les réunions | Un fichier abîmé casserait toute la recherche, et retaper une ligne réécrirait 300 réunions |
| Effacer l'index à chaque changement des lignes, comme le prévoyait la fiche I | Chaque chemin devrait y penser. La fusion du lien l'oubliait, et l'index serait resté périmé. Le nom du fichier le fait seul |
| Des vecteurs en nombres à virgule | Quatre fois plus gros, pour un même ordre des passages à la précision d'une recherche |
| Indexer pendant un enregistrement | Un appel prêté qu'on ne peut pas couper figerait le texte en direct jusqu'à 60 s |
| Mettre le nom des locuteurs dans l'empreinte | Renommer quelqu'un réécrirait l'index de la réunion |
| Hacher la marque `recording` entière | Ce que son auteur avait vu change avec une synchronisation qui ne change aucune ligne |
| Une demande par sorte de recherche | Chaque app aurait à classer le texte, et trois apps referaient le même classement |
| Refaire les vecteurs des passages à chaque question, comme l'app Kotlin | C'est le défaut de #180 : une question coûterait un appel par lot de 16 passages |
| Laisser finir l'appel en cours avant la question | Avec un moteur prêté, l'utilisateur attendrait jusqu'à 60 s. Choix du 15 décembre : l'appel est arrêté, puis refait |
| Un index des mots, ou les lignes repliées gardées en mémoire | Pas avant la mesure. Elle dit maintenant que la lecture des fichiers suffit à dépasser la cible sur le Pixel : T-159 (#408) |
| Proposer les mots des exemples, ou les compter avec ceux de l'utilisateur | Il ne les a jamais dits : un mot qui ne lui parle pas ne lui fait rien gagner. Les exemples pèseraient en plus beaucoup dans ses deux ou trois premières réunions. Choix du 16 décembre |
| Classer les mots par leur compte brut | Les sujets d'il y a trois mois et le nom du projet resteraient en tête. Choix du 16 décembre |
| Garder les comptes de chaque réunion, pour ne recompter que celle qui change | 15 à 30 Mo pour 300 réunions d'une heure. N'en garder que les premiers mots raterait ceux qui reviennent un peu partout. Si T-159 (#408) garde les lignes en mémoire, le compte pourra les lire |
| Proposer des expressions de deux mots (« registre RGPD ») | Plus tard, si les mots seuls ne suffisent pas |
| Proposer les dernières recherches | Elles ne vivent que dans la mémoire de l'app. US-62 (#413) les gardera dans le cœur |
| Un hacheur plus rapide pour la table des mots | Mesuré : 30 ms de gagnées sur 250, pour du code de plus. Le compte n'est refait qu'après un changement du texte |

## Conséquences

- **Règle produit 1** : en debug, depuis que T-60 prête `gateway-embed`, la gateway reçoit le texte de chaque réunion gardée, en arrière-plan. Cela vaut pour tout l'arriéré au premier lancement, puis pour chaque réunion reçue de l'ordinateur. Cela reste dans l'usage admis de la gateway de debug, qui reçoit déjà l'audio. La release n'envoie rien.
- À 384 dimensions, 100 passages pèsent 38 Ko de vecteurs, plus leur texte.
- Le fil liste le dossier une fois au lancement, puis tient la liste lui-même.
- Un fichier qui ne s'ouvre plus, à la bonne empreinte, compte comme indexé jusqu'à ce qu'une question le trouve (décision 21).
- **Règle produit 1, pour une question** : en debug, la gateway reçoit la question, puis au plus 4 passages, et rien d'autre des réunions. Les événements `found` et `answer`, leurs lignes et leurs sources n'ont pas de `Debug` hors des tests : aucun texte de réunion ne peut finir dans un journal.
- Une recherche par mots relit toutes les réunions, sur le fil de l'appelant, et prend jusqu'à 1,2 s sur le Pixel. L'app l'envoie donc d'une file à elle, et seulement quand l'utilisateur lance la recherche (décision 24).
- Depuis T-60 (#191), l'onglet Recherche du téléphone et la feuille Demander de l'iPhone passent par le cœur. L'ordinateur refuse encore cette demande tant qu'il ne la connaît pas.
- **Règle produit 1, pour les mots proposés** : ils ne quittent pas l'appareil. `Suggestions` n'a pas de `Debug` hors des tests, donc aucun mot ne peut finir dans un journal.
- Le premier compte après un lancement, et chaque compte après un changement du texte, relit toutes les réunions sur le fil de l'appelant (décision 33). L'app le demande donc de la file de ses recherches (T-161, #412). Pendant un enregistrement, chaque fenêtre entendue change l'empreinte de la réunion : l'app ne redemande les mots qu'à l'affichage de l'accueil, jamais à chaque changement.
- Les mots courants sont ceux du français. Ceux de l'anglais viendront avec l'anglais, après le Greenlight.

## La mesure

`cargo run --release --example asking` construit 300 réunions d'une heure, de 600 lignes et d'une centaine de passages chacune. Un prêteur y répond tout de suite, avec des vecteurs de 384 dimensions : on mesure ce que coûte le cœur, pas les modèles. Le meilleur de cinq essais, le 15 décembre 2026 :

| | Ordinateur | Pixel 10 (Android 17), deux séries |
| --- | --- | --- |
| Lire les 300 réunions, sans rien chercher | 61 ms | 152 ms |
| Un mot trouvé dans beaucoup de lignes | 105 ms | 169 et 174 ms |
| Deux mots trouvés dans aucune ligne | 104 ms | 157 et 231 ms |
| Une question, de la demande à la réponse lue | 50 ms | 97 et 217 ms |

Sur le Pixel, le pire des cinq essais monte jusqu'à 1,2 s : le téléphone fait autre chose en même temps. Sur l'ordinateur, la recherche par mots prenait 275 ms au premier jet. Elle est descendue à 105 ms grâce à trois changements : les lettres ASCII repliées sans les tables d'Unicode, un seul tampon pour toutes les lignes, et la première lettre comparée avant le mot.

`cargo run --release --example suggesting` construit les mêmes 300 réunions, mais chaque ligne y dit aussi deux mots parmi 2 197 mots inventés, pour que la table des mots ait la taille d'un vrai vocabulaire. Le meilleur de cinq essais, le 16 décembre 2026 :

| | Ordinateur | Pixel 10 (Android 17) |
| --- | --- | --- |
| Lire les 300 réunions, sans rien compter | 63 ms | 98 ms |
| Les mots proposés après une ligne retapée : tout est recompté | 257 ms | 255 ms |
| Les mots proposés, rien n'a changé | 0,1 ms | 0,2 ms |

Sur le Pixel, le pire des cinq essais monte à 280 ms. Sur l'ordinateur, le compte coûte trois fois la lecture. Découper le texte en mots, juger chaque mot (repliement, élision, mots courants) et tenir la table des mots en prennent chacun environ un tiers.

## Ce qui reste ouvert

- **La recherche par mots dépasse la cible de 150 ms sur le Pixel.** La seule lecture des 300 fichiers en prend 150. Il faudrait garder en mémoire les lignes de chaque réunion, repliées, ou bien un index des mots : T-159 (#408) tranchera.
- Le nom d'un locuteur dans la consigne d'une question. Rien ne relie encore l'étiquette d'une ligne à un nom (E2). Quand ce lien existera, le nom se lira dans la réunion au moment de répondre, jamais dans l'index (décision 4).
- Le nom d'un moteur fait son identité : une gateway qui change de modèle sous le même nom garde les vecteurs d'avant.
