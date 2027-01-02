# om_mypy

**Українська** | [English](README.en.md)

Плагін mypy для модулів Odoo. Він читає вихідний код Odoo й ваших модулів і пояснює mypy те, чого той сам не бачить:
з яких класів складається модель, які в неї поля й методи і що з цього видно з вашого модуля. Odoo не запускається,
база даних не потрібна.

Підтримуються Odoo 17.0, 18.0, 19.0 і 20.0. Анотувати свій код не обов'язково.

## Швидкий початок

Потрібен Linux і Python 3.10 чи новіший (для Odoo 20 – 3.12). Rust не потрібен.

**1. Встановіть** останній випуск, краще в те середовище, де стоять бібліотеки Odoo: тоді mypy знає і їхні типи.

Через `pip`:

```bash
pip install -r https://github.com/TesaLazarenko/om_mypy/releases/latest/download/install.txt
```

Або через [`uv`](https://docs.astral.sh/uv/):

```bash
uv pip install -r https://github.com/TesaLazarenko/om_mypy/releases/latest/download/install.txt
```

Обидві команди самі беруть готовий пакет для вашої системи (x86-64 чи ARM) разом із mypy, і вони ж оновлюють плагін.
Певну версію дає адреса з її тегом: `…/releases/download/v0.2.1/install.txt`.

Якщо ваш проєкт ведеться через `uv` і має в `pyproject.toml` розділ `[project]`, додайте плагін до його залежностей:

```bash
uv add --dev "$(curl -fsSL https://github.com/TesaLazarenko/om_mypy/releases/latest/download/install.txt | grep "$(uname -m)")"
```

Команда бере останній випуск і закріплює його в проєкті, а для оновлення виконайте її ще раз. Записується пакет лише для
такого процесора, як у вас: на іншому `uv` плагін пропустить.

**2. Скажіть, де лежить Odoo.** Створіть `pyproject.toml` у теці зі своїми модулями:

```text
project/
├── odoo/                 клон Odoo
└── my_addons/
    ├── pyproject.toml    налаштування
    └── sale_note/        ваш модуль
```

```toml
[tool.om_mypy]
odoo = "../odoo"
addons = ["."]
```

**3. Запустіть** у теці з `pyproject.toml`:

```bash
om-mypy
```

Команда перевірить усі ваші модулі й покаже файл і рядок кожної помилки, а якщо їх немає – `Success`:

```text
sale_note/models/sale_order.py:9: error: Odoo model "sale.order.line" has no field "nmae"; did you mean "name"?  [odoo-field]
sale_note/models/sale_order.py:15: error: Odoo model "res.partner" has no attribute "emial"; did you mean "email"?  [attr-defined]
Found 2 errors in 1 file (checked 4 source files)
```

Щоб перевірити один модуль, назвіть його: `om-mypy sale_note`. Перший запуск довший, далі працює кеш.

Що далі: [повний список перевірок](#що-він-знаходить), [підказки в редакторі](#редактори),
[власні налаштування mypy](#власні-налаштування-mypy), [як вимкнути повідомлення](#як-вимкнути-повідомлення).

## Що він знаходить

```python
class SaleOrder(models.Model):
    _inherit = "sale.order"

    note_count = fields.Integer(compute="_compute_note_count")

    @api.depends("order_line.nmae")
    def _compute_note_count(self):
        for order in self:
            order.note_count = len(order.order_line.filtered("name"))

    def action_note(self):
        reveal_type(self.partner_id.country_id.code)
        if self.state == "confirmed":
            self.write({"client_order_ref": 5, "note_cuont": 1})
        self.env["stock.picking"].search([("origin", "=", self.name)])
        return self.partner_id.emial
```

```text
sale_order.py:10: error: Odoo model "sale.order.line" has no field "nmae"; did you mean "name"?  [odoo-field]
sale_order.py:15: note: Revealed type is "str"
sale_order.py:16: error: "confirmed" is not a key of the selection "state" (draft, sent, sale, cancel)  [odoo-value]
sale_order.py:17: error: Odoo model "sale.order" has no field "note_cuont"; did you mean "note_count"?  [odoo-field]
sale_order.py:18: error: Odoo model "stock.picking" belongs to the module "stock", which is not among the dependencies of "sale_note"  [odoo-depends]
sale_order.py:19: error: Odoo model "res.partner" has no attribute "emial"; did you mean "email"?  [attr-defined]
```

| Код | Про що повідомлення |
|---|---|
| `attr-defined` | у моделі немає такого поля чи методу |
| `odoo-model` | моделі не існує або Odoo не завантажує файл із її класом чи завантажує його запізно |
| `odoo-depends` | модель або запис з XML id належить модулю, якого немає серед залежностей |
| `odoo-field` | хибна назва поля в рядку: `related`, `depends`, `constrains`, `onchange`, `_order`, `mapped`, `create`, `write`…; невідомий параметр поля: `fields.Char(requierd=True)`; стовпець в обмеженні SQL; обмеження, якого Odoo не візьме: `_sql_constraints` з версії 19.0 або `models.Constraint` з назвою без `_` на початку; `search_default_…` без такого фільтра; ключ рядка, якого не читав `read` |
| `odoo-method` | хибна назва методу в `compute`, `inverse`, `search`, `selection`, `group_expand` |
| `odoo-domain` | умова домену, яка не спрацює: оператор, шлях, поле без пошуку, id запису іншої моделі, значення не того типу |
| `odoo-value` | поле не приймає такого значення, id належить запису іншої моделі, у `Selection` немає такого ключа, а в Odoo – такого `ondelete`, `aggregator` чи функції `_read_group` |
| `odoo-xmlid` | XML id, якого немає в жодному файлі даних, або запис не тієї моделі: `env.ref`, `has_group`, `groups=`, `_for_xml_id`, `t-call`, `report_name` |
| `odoo-data` | файл даних, який Odoo не завантажить: зламаний XML або файл із маніфесту, якого немає |

Ті самі назви перевіряються у файлах XML і CSV з маніфесту: моделі, поля й значення записів, `ref`, `eval`, `%(…)d`,
подання з їхніми кнопками, доменами й умовами, меню, групи. Повідомлення показує рядок файла:

```text
views/sale_order.xml:14: error: Odoo model "sale.order" has no field "note_cuont"; did you mean "note_count"?  [odoo-field]
```

Решта повідомлень – звичайні повідомлення mypy: хибні аргументи методів, несумісні типи, `None` там, де його не
чекають.

### Як вимкнути повідомлення

- в одному рядку Python: `# type: ignore[odoo-field]`, код стоїть у кінці повідомлення;
- в одному рядку XML: `<!-- type: ignore -->`;
- в усьому проєкті: `disable_error_code` у [налаштуваннях mypy](#власні-налаштування-mypy).

## Налаштування

Розділ `[tool.om_mypy]` у `pyproject.toml` має два ключі:

| Ключ | Що вказати |
|---|---|
| `odoo` | тека з пакетом `odoo`: клон репозиторію Odoo або `site-packages`. Стандартні модулі додаються самі |
| `addons` | теки, у яких **лежать** модулі: ваші та OCA. Без цього ключа – тека самого `pyproject.toml` |

Шляхи рахуються від теки з `pyproject.toml`. Команду можна запускати в цій теці або в будь-якій під нею. Вона перевіряє
всі модулі з `addons`. Можна назвати окремі модулі, а після `--` – параметри mypy:

```bash
om-mypy sale_note -- --strict
```

Перший запуск довший: mypy читає Odoo й залежності модулів. Далі він бере їх із кешу `.mypy_cache`, а якщо нічого не
змінилося, відповідь приходить приблизно за секунду. Заміри: [docs/performance.md](docs/performance.md).

### Редактори

Pyright, VS Code і PyCharm не запускають плагіни mypy. Для них команда записує типи моделей такими, якими їх бачать
названі модулі:

```bash
om-mypy --stubs typings sale_note
```

Тоді `self.env["sale.order"].` підказує поля моделі, а `partner_id.country_id.code` має тип. Якщо модулів не назвати,
враховуються всі з `addons`. Вкажіть редактору цю теку:

- Pyright: `"stubPath": "typings"` у `pyrightconfig.json`;
- VS Code: `"python.analysis.stubPath": "typings"`;
- PyCharm: позначте `typings` як теку з джерелами (у самому PyCharm ще не перевірено).

Після нових моделей чи полів запустіть команду ще раз. У теці лежать посилання на Odoo й модулі, тому не додавайте її в
git. Не додавайте її і в `mypy_path`: плагіну вона не потрібна.

### AI-агенти

Є готовий [скіл](skills/om-mypy/SKILL.md): він каже агенту перевіряти модуль командою `om-mypy` після кожної зміни й
пояснює, як читати повідомлення. Для Claude Code його встановлює ця команда:

```bash
curl -fL --create-dirs -o ~/.claude/skills/om-mypy/SKILL.md https://raw.githubusercontent.com/TesaLazarenko/om_mypy/main/skills/om-mypy/SKILL.md
```

Щоб дати скіл усій команді, покладіть файл у `.claude/skills/om-mypy/` свого проєкту. Сам плагін скіл не встановлює:
спершу зробіть кроки зі [швидкого початку](#швидкий-початок).

### Власні налаштування mypy

Без них `om-mypy` вмикає `check_untyped_defs`, `ignore_missing_imports` та `allow_redefinition`. Якщо в проєкті є
`mypy.ini` або розділ `[tool.mypy]`, діють вони, тож додайте туди плагін. Налаштування шукаються від поточної теки вгору
до теки з `[tool.om_mypy]`.

```toml
[tool.mypy]
plugins = ["om_mypy.plugin"]
check_untyped_defs = true
ignore_missing_imports = true
allow_redefinition = true
```

Без `check_untyped_defs` mypy пропускає методи без анотацій, а таких в Odoo більшість.

З `allow_redefinition` змінна може міняти тип (`orders = orders.read(["name"])`), як це часто буває в Odoo. Без нього
mypy вважає помилкою і саме присвоєння, і те, що йде за ним. На 36 стандартних модулях Odoo 18 з цією опцією
повідомлень менше на 17 %.

### Анотації

Анотації необов'язкові, але з ними mypy перевіряє більше. Клас моделі в анотації означає записи моделі:

```python
def _prepare_note(self, partner: ResPartner) -> dict[str, Any]: ...
```

Порожнє поле в Odoo читається як `False`, тому необов'язкове текстове поле має тип `str | Literal[False]`. Для
`required=True` це просто `str`.

## Чого він не знає

- **XML id, складені під час роботи** (`env.ref(f"account.{company.id}_tax")`), дають `Any`. Решту плагін знаходить у
  файлах XML і CSV, які перелічує маніфест.
- **Python усередині XML**: код серверних дій і вирази `t-if`, `t-out` у шаблонах не перевіряються.
- **Поля з бази даних** і Odoo Studio (`x_…`) невідомі: у коді їх немає.
- **Словник, який не йде в запис.** Коли метод передає `vals` у `create`, `write`, `new` чи `copy`, кожен ключ звіряється
  зі своїм полем. Для інших словників і для функцій поза класами mypy після `vals = {"name": "x"}` вважає всі значення
  рядками й заперечить `vals["price"] = 1`. Допомагає анотація `vals: dict[str, Any] = {…}`.
- **Недоступні модулі.** Якщо Odoo не може завантажити модуль (бракує залежності, `installable: False`, інша версія),
  команда каже про це й перевіряє його частково. Якщо бракує залежності, плагін мовчить про назви, які вона могла б
  дати: XML id, поля, ключі `Selection`, методи `super()`.
- **Необов'язкові методи.** Після `hasattr(super(), "x")` файл може викликати `super().x()`: його дає інший модуль.
- **Необов'язкові модулі.** Якщо файл перевіряє, чи є модель або поле (`"sale.order" in self.env`,
  `hasattr(self, "x")`, `"x" in self._fields`, `"x" in record`), плагін мовчить про цю назву в усьому файлі. Пошук у
  значеннях (`"x" in vals`, `vals.get("x")`) такою перевіркою не є. Так само можна запитати про модуль:
  `env["ir.module.module"]._get("sale").state == "installed"`; тоді плагін мовчить про моделі, поля й записи, які дає
  `sale`. Пошук (`env["ir.module.module"].search([("name", "=", "sale")])`) і `env.ref("base.module_sale")` теж є
  таким запитанням. Якщо коду цього модуля немає (наприклад, він з Enterprise), плагін мовчить в усьому файлі про
  невідомі моделі й поля, крім схожих на наявні: це описки. Перевірка моделі модуля (`"sale.order" in self.env`) або його запису
  (`env.ref("sale.…", raise_if_not_found=False)`) означає те саме.

Повний перелік меж і те, як усе влаштовано: [docs/how-it-works.md](docs/how-it-works.md). Частка хибних повідомлень і
зрілість проєкту: [docs/quality.md](docs/quality.md).

## Розробка

Готові пакети є лише для Linux. На macOS плагін можна зібрати з коду, але там його не перевіряли. Для цього потрібні
[Rust](https://rustup.rs) і git:

```bash
pip install git+https://github.com/TesaLazarenko/om_mypy.git
```

Тести:

```bash
cargo test
```

```bash
OM_MYPY_ODOO_SOURCES=/src/odoo uv run pytest
```

`OM_MYPY_ODOO_SOURCES` – тека, у якій лежать `17.0`, `18.0`, `19.0` і `20.0` з кодом Odoo. Без неї тести, яким потрібна
Odoo, пропускаються.

Ліцензія: [Apache-2.0](LICENSE). Ліцензії сторонніх бібліотек у готовому пакеті:
[LICENSE-THIRD-PARTY](LICENSE-THIRD-PARTY).
