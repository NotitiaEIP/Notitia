# DESIGN.md du site

La charte de l'app, le `DESIGN.md` de la racine, donne au site ses couleurs, sa police et sa façon d'écrire : le violet, Schibsted Grotesk, le vouvoiement. Ce fichier ajoute ce qui est propre au site : la composition d'une page produit, inspirée des pages iPhone d'Apple. On en reprend la retenue et le rythme, jamais l'identité.

| En bref | |
| --- | --- |
| Page | Blanche, coupée de bandes gris clair sur toute la largeur |
| Titre | Très grand, centré, en 600 et serré, jamais en 700 |
| Produit | Une vraie capture, juste sous ses mots, sans ombre |
| Cartes | Blanches sur une bande, coins de 28, sans ombre ni bordure |
| Accent | Le violet, seulement pour les liens et les boutons d'action |
| Rythme | 90 px entre deux bandes, 20 px entre éléments liés, 28 px dans une carte |

## Les variables

Tout vient de `src/styles/tokens.css`. Ses premières variables recopient la charte de l'app ; les suivantes sont celles du site.

| Variable | Rôle |
| --- | --- |
| `--canvas` | Le fond blanc de la page et des chapitres (`--background` de l'app en sombre) |
| `--band` | Le fond gris clair d'une bande pleine largeur, et du pied de page |
| `--panel` | Une carte posée sur une bande |
| `--ring` | Le filet de 1 px qui détache un élément sans ombre |
| `--kicker` | Le petit titre au-dessus d'un grand : le nom du produit, le sujet d'un chapitre, le titre d'une carte |
| `--hero` | Le titre de l'accueil, de 40 à 80 px selon la largeur |
| `--statement` | Le titre qui ouvre un chapitre, de 32 à 40 px |
| `--lead` | Le texte sous un grand titre, de 19 à 21 px |
| `--tight` | L'interlettrage des grands titres, -0,015 em |
| `--section-gap` | L'espace en haut et en bas d'une bande, de 64 à 90 px |
| `--element-gap` | L'espace entre éléments liés, 20 px |
| `--panel-padding` | L'intérieur d'une carte, 28 px |
| `--radius-card` | Les coins des cartes et des captures, 28 px |
| `--page-max-width` | La largeur d'une page en bandes, 980 px |
| `--content-max-width` | La largeur d'un texte à lire, 640 px |

## Composer une page

- **Une page en bandes** (`<Base bands>`) alterne `canvas` et `band`, chacune sur toute la largeur, avec son contenu dans un `.page` de 980 px. Une page de texte, comme la confidentialité, garde sa colonne de 640 px.
- **L'ouverture** : le nom en `--kicker`, le titre en `--hero`, une ou deux phrases en `--lead`, puis un bouton et un lien « … › » côte à côte, et la capture du produit juste dessous.
- **Un chapitre sur une bande** : son titre en `--statement` à gauche, un lien « … › » à droite, puis des cartes `--panel`.
- **Un chapitre éditorial** : un petit sujet en `--kicker`, une phrase forte en `--statement` alignée à gauche, un texte en `--lead`, puis la capture.
- **L'en-tête** reste en haut et laisse voir la page en flou derrière lui ; le pied de page est une bande.

## La scène 3D de l'accueil

Sous le titre, un portable, ou un téléphone quand la page est étroite, affiche Notitia. Au défilement, il tourne pour se mettre face au visiteur, puis la vue plonge dans son écran et se fond dans la bande qui suit. En remontant, tout repart en arrière.

- **Rien ne bouge seul** : la scène suit le défilement et s'arrête avec lui. Pas de rotation automatique ni de vidéo.
- **Des appareils génériques**, dessinés en code (`src/scripts/devices.js`) : ni logo ni forme propre à une marque, en graphite sur une page claire et en argent sur une page sombre.
- **Un vrai écran** : une capture de l'app, jamais une maquette.
- **Pour tous** : sans WebGL, ou si le visiteur a demandé moins d'animations, la capture reste à sa place, sans rien télécharger de plus.

## À faire

- Alterner la page blanche et les bandes gris clair : la profondeur vient des surfaces, pas des ombres.
- Montrer le produit en grand, juste sous ses mots : une vraie capture de l'app, aux coins de 28.
- Titrer en 600, serré de -0,015 em, avec `text-wrap: balance` pour équilibrer les lignes.
- Un seul bouton plein par bloc, en violet ; les autres chemins sont des liens « … › ».
- Séparer par la couleur des surfaces, ou un filet de 1 px quand une capture blanche touche une page blanche.
- Laisser respirer : `--section-gap` entre deux bandes, jamais moins de 64 px.

## À éviter

- Une ombre sur une carte, une capture ou un bouton.
- Un dégradé : la couleur vient du produit.
- Un titre en 700, ou plus grand que `--hero`.
- Une pastille de couleur pour dire un état : le titre de la bande, ou un mot en petit, suffisent.
- Des coins de 8, 12 ou 16 sur les cartes du site : c'est 28.
- Le violet en fond de bande ou pour un texte courant.
- SF Pro ou le bleu d'Apple : on s'inspire de la composition, pas de l'identité. SF Pro n'est d'ailleurs pas sous licence pour le web.
- Une police, une image ou un script venus d'un autre site.

## Vérifier une page

Avant une PR qui change une page : la regarder à 360 px de large et sur un écran d'ordinateur, en clair et en sombre, avec le texte du navigateur agrandi à 200 %, et la parcourir au clavier, du lien « Aller au contenu » au pied de page.
