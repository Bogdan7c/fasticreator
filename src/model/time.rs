//! Точная модель времени документа.
//! Время хранится целым числом тиков: только целые значения дают воспроизводимую
//! арифметику, точные сравнения и отсутствие накопления погрешности между кадрами.

// Импортируем причину отказа модели: время тоже валидируется.
use crate::model::error::ModelError;
// Импортируем точную дробь для умножения и деления времени.
use crate::model::rational::Rational;

// Число тиков в одной секунде: один тик равен 1/35 280 000 секунды.
//
// Константа выбрана как наименьшее общее кратное знаменателей типовых частот:
// 24, 25, 30, 50 и 60 кадров в секунду, телевизионных 24000/1001 и 30000/1001,
// а также частот звука 44 100 и 48 000 Гц. Поэтому границы кадра и звукового
// сэмпла ложатся на целое число тиков, и дроби вида 1001/30000 не теряют точность.
//
// Проверка точности закреплена тестами `tick_base_is_exact_for_typical_rates`
// и `broadcast_frame_duration_is_exact`.
pub const TICKS_PER_SECOND: i64 = 35_280_000;

// Момент времени документа.
// Полуоткрытые интервалы, сравнение и сортировка работают по целым тикам, а не по пикселям экрана.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Time {
    // Количество тиков от начала координат времени документа.
    ticks: i64,
}

// Реализация создания времени и арифметики по нему.
impl Time {
    // Нулевой момент: начало координат времени документа.
    pub const ZERO: Self = Self { ticks: 0 };

    // Собираем время из готового числа тиков.
    pub const fn from_ticks(ticks: i64) -> Self {
        // Запоминаем число тиков без изменений.
        Self { ticks }
    }

    // Отдаём число тиков для отладки, тестов и будущего формата проекта.
    pub const fn ticks(self) -> i64 {
        // Возвращаем сохранённое число тиков.
        self.ticks
    }

    // Проверяем, лежит ли время раньше нуля.
    pub const fn is_negative(self) -> bool {
        // Отрицательное число тиков означает позицию до начала координат.
        self.ticks < 0
    }

    // Переводим секунды (число с плавающей точкой) в точное время документа.
    // Единственное место, где секунды входят в документ: дальше живут только тики.
    pub fn try_from_secs_f64(seconds: f64) -> Result<Self, ModelError> {
        // Нечисловое значение и бесконечность временем не являются.
        if !seconds.is_finite() {
            return Err(ModelError::NotFiniteTime);
        }
        // Переводим секунды в тики.
        let scaled = seconds * TICKS_PER_SECOND as f64;
        // Проверяем границы представимого диапазона до округления.
        if scaled >= i64::MAX as f64 || scaled <= i64::MIN as f64 {
            return Err(ModelError::TimeOutOfRange);
        }
        // Округляем до ближайшего тика: половина уходит от нуля (правило `f64::round`).
        Ok(Self {
            ticks: scaled.round() as i64,
        })
    }

    // Переводим время в секунды для экранных вычислений и отладочных подписей.
    pub fn as_secs_f64(self) -> f64 {
        // Делим тики на размер тика: точность здесь нужна только для пикселей.
        self.ticks as f64 / TICKS_PER_SECOND as f64
    }

    // Складываем два момента времени с проверкой границ.
    pub fn checked_add(self, other: Self) -> Result<Self, ModelError> {
        // Считаем сумму в расширенном типе, чтобы увидеть переполнение.
        let sum = i128::from(self.ticks) + i128::from(other.ticks);
        // Переводим результат обратно в представимый диапазон.
        Self::from_extended(sum)
    }

    // Вычитаем один момент времени из другого с проверкой границ.
    pub fn checked_sub(self, other: Self) -> Result<Self, ModelError> {
        // Считаем разность в расширенном типе, чтобы увидеть переполнение.
        let difference = i128::from(self.ticks) - i128::from(other.ticks);
        // Переводим результат обратно в представимый диапазон.
        Self::from_extended(difference)
    }

    // Умножаем время на дробь: так длина клипа переводится в длину источника и обратно.
    pub fn multiplied(self, factor: Rational) -> Result<Self, ModelError> {
        // Умножаем тики на числитель дроби в расширенном типе.
        let product = i128::from(self.ticks) * i128::from(factor.numerator());
        // Делим на знаменатель с округлением половины от нуля.
        Self::rounded_division(product, i128::from(factor.denominator()))
    }

    // Делим время на дробь: так длительность источника переводится в длину клипа.
    pub fn divided(self, factor: Rational) -> Result<Self, ModelError> {
        // На нулевую дробь делить нельзя: такая операция не определена.
        if factor.is_zero() {
            return Err(ModelError::ZeroDivisor);
        }
        // Перемножаем тики и знаменатель дроби в расширенном типе.
        let product = i128::from(self.ticks) * i128::from(factor.denominator());
        // Делим на числитель дроби с округлением половины от нуля.
        Self::rounded_division(product, i128::from(factor.numerator()))
    }

    // Умножаем время на дробь с насыщением на границах представимого диапазона.
    // Путь для производных величин документа: паниковать на границах нельзя,
    // а попасть в них можно только искусственно подменив данные.
    pub(crate) fn multiplied_saturating(self, factor: Rational) -> Self {
        // Обычный путь даёт точное значение.
        self.multiplied(factor).unwrap_or_else(|_| {
            // На границе зажимаемся по знаку исходного времени.
            if self.is_negative() {
                Self::from_ticks(i64::MIN)
            } else {
                Self::from_ticks(i64::MAX)
            }
        })
    }

    // Делим время на дробь с насыщением на границах представимого диапазона.
    pub(crate) fn divided_saturating(self, factor: Rational) -> Self {
        // Обычный путь даёт точное значение.
        self.divided(factor).unwrap_or_else(|_| {
            // На границе зажимаемся по знаку исходного времени.
            if self.is_negative() {
                Self::from_ticks(i64::MIN)
            } else {
                Self::from_ticks(i64::MAX)
            }
        })
    }

    // Переводим расширенное значение в представимое время.
    fn from_extended(value: i128) -> Result<Self, ModelError> {
        // Проверяем, что значение помещается в i64.
        let ticks = i64::try_from(value).map_err(|_| ModelError::TimeOutOfRange)?;
        // Собираем момент времени из проверенного значения.
        Ok(Self { ticks })
    }

    // Делим целое на целое с округлением половины от нуля.
    // Единое правило округления документа: половина тика уходит от нуля,
    // а ненулевая величина никогда не превращается в ноль.
    fn rounded_division(numerator: i128, denominator: i128) -> Result<Self, ModelError> {
        // Удваиваем числитель, чтобы решить судьбу половины тика.
        let doubled = numerator * 2;
        // Считаем модуль результата: floor((2·|числитель| + знаменатель) / (2·знаменатель)).
        let magnitude = (doubled.abs() + denominator) / (denominator * 2);
        // Возвращаем знак исходного числителя.
        let rounded = if numerator < 0 { -magnitude } else { magnitude };
        // Ненулевая величина не должна исчезать из-за округления.
        let rounded = if rounded == 0 && numerator != 0 {
            // Оставляем минимальный ненулевой тик с тем же знаком.
            if numerator < 0 { -1 } else { 1 }
        } else {
            // Иначе оставляем честно округлённое значение.
            rounded
        };
        // Переводим результат в представимый диапазон времени.
        Self::from_extended(rounded)
    }
}

// Полуоткрытый интервал времени `[начало, конец)`.
// Такой интервал удобен монтажу: конец одного клипа может совпадать с началом следующего.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    // Первый тик, входящий в интервал.
    start: Time,
    // Первый тик за пределами интервала.
    end: Time,
}

// Реализация создания и чтения интервала.
impl TimeRange {
    // Создаём интервал из начала и конца с проверкой смысла.
    pub fn new(start: Time, end: Time) -> Result<Self, ModelError> {
        // Документ не знает отрицательных позиций: такой интервал отклоняем.
        if start.is_negative() {
            return Err(ModelError::RangeBeforeZero);
        }
        // Полуоткрытый интервал обязан содержать хотя бы один тик.
        if start >= end {
            return Err(ModelError::RangeEmpty);
        }
        // Собираем проверенный интервал.
        Ok(Self { start, end })
    }

    // Собираем интервал из значений, про которые модуль уже знает, что они согласованы.
    // Область видимости ограничена крейтом: снаружи такой путь недоступен.
    pub(crate) fn assume(start: Time, end: Time) -> Self {
        // Проверяем инвариант в отладочной сборке, чтобы ошибку было видно на тестах.
        debug_assert!(
            // Начало обязано быть неотрицательным.
            !start.is_negative(),
            // Начало обязано быть строго раньше конца.
            "интервал времени собран с неверными границами"
        );
        // Проверяем непустоту интервала.
        debug_assert!(start < end, "интервал времени не может быть пустым");
        // Возвращаем интервал без повторной проверки в релизной сборке.
        Self { start, end }
    }

    // Отдаём начало интервала.
    pub const fn start(self) -> Time {
        // Возвращаем первый тик интервала.
        self.start
    }

    // Отдаём конец интервала: сам конец в интервал не входит.
    pub const fn end(self) -> Time {
        // Возвращаем первый тик за пределами интервала.
        self.end
    }

    // Считаем длительность интервала.
    pub const fn duration(self) -> Time {
        // Длительность положительна по построению интервала.
        Time {
            // Разность концов всегда больше нуля.
            ticks: self.end.ticks - self.start.ticks,
        }
    }

    // Проверяем, входит ли момент времени в интервал.
    pub const fn contains(self, time: Time) -> bool {
        // Полуоткрытый интервал включает начало и не включает конец.
        self.start.ticks <= time.ticks && time.ticks < self.end.ticks
    }

    // Проверяем, пересекаются ли два полуоткрытых интервала.
    //
    // Клипы, стоящие вплотную друг к другу, не пересекаются: конец одного не входит в него
    // и потому может совпадать с началом следующего. Именно это правило и означает
    // «конфликт размещения» на дорожке, поэтому оно живёт в модели времени, а не в UI.
    pub const fn intersects(self, other: Self) -> bool {
        // Общий тик существует только тогда, когда каждый интервал начинается раньше конца другого.
        self.start.ticks < other.end.ticks && other.start.ticks < self.end.ticks
    }
}

// Отрезок времени, который может быть пустым.
//
// Рабочий диапазон проекта и видимый диапазон таймлайна выражаются им одним: у пустого проекта
// оба пусты, и это честное состояние, а не ошибка. `TimeRange` документа для этого не годится —
// он требует хотя бы одного тика внутри, потому что описывает клип.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSpan {
    // Начало отрезка включительно.
    start: Time,
    // Конец отрезка исключительно: он может совпадать с началом.
    end: Time,
}

// Реализация создания и чтения отрезка.
impl TimeSpan {
    // Собираем отрезок и приводим концы в порядок: начало до нуля не бывает, конец не раньше начала.
    pub fn new(start: Time, end: Time) -> Self {
        // Отрицательное время в документе не встречается: такое начало считаем нулевым.
        let start = if start.is_negative() {
            Time::ZERO
        } else {
            start
        };
        // Вывернутый отрезок превращаем в пустой, а не молча переносим конец влево.
        let end = if end < start { start } else { end };
        // Собираем проверенный отрезок.
        Self { start, end }
    }

    // Описываем рабочий диапазон проекта: от начала координат до конца содержимого.
    // Маркеры длительность не удлиняют: политика взята у документа (шаг 02).
    pub fn of_project(content_end: Time) -> Self {
        // Документ начинается с нуля, конец приходит от содержимого дорожек.
        Self::new(Time::ZERO, content_end)
    }

    // Отдаём начало отрезка.
    pub const fn start(self) -> Time {
        // Возвращаем сохранённое начало.
        self.start
    }

    // Отдаём конец отрезка: сам конец в отрезок не входит.
    pub const fn end(self) -> Time {
        // Возвращаем сохранённый конец.
        self.end
    }

    // Считаем длительность отрезка.
    pub const fn duration(self) -> Time {
        // Разность концов неотрицательна по построению отрезка.
        Time::from_ticks(self.end.ticks() - self.start.ticks())
    }
}

// Тесты времени: точность базы, округление, интервалы.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля времени.
    use super::*;

    // Проверяем, что база тиков делит секунду на типовые частоты без остатка.
    #[test]
    // Тест точности единицы времени.
    fn tick_base_is_exact_for_typical_rates() {
        // Перебираем типовые частоты кадров и звука как числа делений в секунду.
        for divisions_per_second in [24_i64, 25, 30, 48, 50, 60, 44_100, 48_000, 24_000, 30_000] {
            // Утверждаем, что секунда делится на них без остатка.
            assert_eq!(
                TICKS_PER_SECOND % divisions_per_second,
                0,
                "база тиков не делит секунду на {divisions_per_second}"
            );
        }
    }

    // Проверяем, что телевизионный кадр 1001/30000 ложится на целое число тиков.
    #[test]
    // Тест точности телевизионной частоты.
    fn broadcast_frame_duration_is_exact() {
        // Считаем длительность одного кадра как секунду, умноженную на 1001/30000.
        let frame = Time::from_ticks(TICKS_PER_SECOND)
            .multiplied(Rational::new(1001, 30_000).unwrap())
            .unwrap();
        // Утверждаем точное значение: 1176 тиков на деление 30000, умноженное на 1001.
        assert_eq!(frame.ticks(), 1_177_176);
        // Проверяем, что тридцать кадров дают ровно тридцать одну тысячную секунды сверх секунды.
        let thirty_frames = frame.multiplied(Rational::whole(30)).unwrap();
        // Утверждаем точное значение без накопления погрешности.
        assert_eq!(thirty_frames.ticks(), 35_315_280);
        // Проверяем, что сто кадров дают ровно 1001/1000 секунды.
        let hundred_frames = frame.multiplied(Rational::whole(100)).unwrap();
        // Утверждаем кратность: 1 177 176 тиков на кадр, умноженные на сто.
        assert_eq!(hundred_frames.ticks(), 117_717_600);
    }

    // Проверяем округление секунд в тики.
    #[test]
    // Тест перевода секунд.
    fn seconds_are_converted_with_rounding() {
        // Двадцать сотых секунды дают ровное число тиков.
        assert_eq!(
            Time::try_from_secs_f64(0.2).unwrap().ticks(),
            TICKS_PER_SECOND / 5
        );
        // Нечисловое значение времени не принимается.
        assert_eq!(
            Time::try_from_secs_f64(f64::NAN),
            Err(ModelError::NotFiniteTime)
        );
        // Бесконечность тоже не является временем.
        assert_eq!(
            Time::try_from_secs_f64(f64::INFINITY),
            Err(ModelError::NotFiniteTime)
        );
    }

    // Проверяем, что ненулевая величина не исчезает при округлении.
    #[test]
    // Тест правила «ненулевое остаётся ненулевым».
    fn tiny_scaled_value_keeps_one_tick() {
        // Один тик, поделённый на тысячу, честно округлился бы в ноль.
        let scaled = Time::from_ticks(1).divided(Rational::whole(1000)).unwrap();
        // Утверждаем, что время сохранило минимальный ненулевой шаг.
        assert_eq!(scaled.ticks(), 1);
    }

    // Проверяем, что деление на нулевую дробь отклоняется, а не молча даёт ноль.
    #[test]
    // Тест запрета деления на ноль.
    fn division_by_zero_factor_is_rejected() {
        // Делим секунду на нулевую дробь.
        let result = Time::from_ticks(TICKS_PER_SECOND).divided(Rational::whole(0));
        // Утверждаем точную причину отказа.
        assert_eq!(result, Err(ModelError::ZeroDivisor));
    }

    // Проверяем полуоткрытость интервала.
    #[test]
    // Тест границ интервала.
    fn range_is_half_open() {
        // Создаём интервал от десяти до двадцати секунд.
        let range = TimeRange::new(
            Time::try_from_secs_f64(10.0).unwrap(),
            Time::try_from_secs_f64(20.0).unwrap(),
        )
        .unwrap();
        // Начало входит в интервал.
        assert!(range.contains(range.start()));
        // Конец в интервал не входит.
        assert!(!range.contains(range.end()));
        // Длительность равна десяти секундам.
        assert_eq!(
            range.duration().ticks(),
            Time::try_from_secs_f64(10.0).unwrap().ticks()
        );
    }

    // Проверяем отказ от некорректных интервалов.
    #[test]
    // Тест отклонения пустого и отрицательного интервала.
    fn invalid_ranges_are_rejected() {
        // Создаём момент времени для проверок.
        let ten = Time::try_from_secs_f64(10.0).unwrap();
        // Интервал с нулевой длительностью не является клипом.
        assert_eq!(TimeRange::new(ten, ten), Err(ModelError::RangeEmpty));
        // Перевёрнутый интервал тоже отклоняется.
        assert_eq!(
            TimeRange::new(Time::try_from_secs_f64(20.0).unwrap(), ten),
            Err(ModelError::RangeEmpty)
        );
        // Интервал с началом до нуля отклоняется.
        assert_eq!(
            TimeRange::new(Time::from_ticks(-1), ten),
            Err(ModelError::RangeBeforeZero)
        );
    }

    // Проверяем отрезок, который может быть пустым: у пустого проекта такой рабочий диапазон.
    #[test]
    fn possibly_empty_span_is_allowed() {
        // Пустой отрезок в начале координат: пустой проект выражается именно так.
        let empty = TimeSpan::new(Time::ZERO, Time::ZERO);
        assert_eq!(empty.duration(), Time::ZERO);
        // Вывернутые концы не создают отрицательной длительности.
        let flipped = TimeSpan::new(Time::try_from_secs_f64(10.0).unwrap(), Time::ZERO);
        assert_eq!(flipped.duration(), Time::ZERO);
        // Отрицательное начало приводится к нулю.
        let negative = TimeSpan::of_project(Time::try_from_secs_f64(-5.0).unwrap());
        assert_eq!(negative.start(), Time::ZERO);
        assert_eq!(negative.duration(), Time::ZERO);
        // Непустой отрезок хранит свои концы без изменений.
        let span = TimeSpan::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap());
        assert_eq!(span.start(), Time::ZERO);
        assert_eq!(span.duration(), Time::try_from_secs_f64(2.0).unwrap());
    }

    // Проверяем пересечение полуоткрытых интервалов: вплотную стоящие клипы не пересекаются.
    #[test]
    fn half_open_ranges_intersect_only_when_they_share_a_tick() {
        // Два интервала вплотную: [0,1) и [1,2).
        let first =
            TimeRange::new(Time::ZERO, Time::from_ticks(35_280_000)).expect("интервал верен");
        let second = TimeRange::new(Time::from_ticks(35_280_000), Time::from_ticks(70_560_000))
            .expect("интервал верен");
        // Общего тика нет: конец первого не входит в него.
        assert!(!first.intersects(second));
        assert!(!second.intersects(first));
        // Сдвиг влево на один тик создаёт настоящее пересечение.
        let overlapping =
            TimeRange::new(Time::from_ticks(35_279_999), Time::from_ticks(70_560_000))
                .expect("интервал верен");
        assert!(first.intersects(overlapping));
        assert!(overlapping.intersects(first));
        // Интервал, лежащий внутри другого, пересекается с ним.
        let inner = TimeRange::new(Time::from_ticks(10_000_000), Time::from_ticks(20_000_000))
            .expect("интервал верен");
        assert!(first.intersects(inner));
        // Разнесённые интервалы не пересекаются.
        let far = TimeRange::new(Time::from_ticks(80_000_000), Time::from_ticks(90_000_000))
            .expect("интервал верен");
        assert!(!first.intersects(far));
    }
}
