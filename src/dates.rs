use crate::config::Language;

pub fn format_local_date(dow: u16, day: u16, month: u16, lang: Language) -> String {
    let days_es = ["Domingo", "Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado"];
    let months_es = [
        "enero", "febrero", "marzo", "abril", "mayo", "junio",
        "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre",
    ];
    let days_en = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let months_en = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    let di = (dow as usize) % 7;
    let mi = (month.saturating_sub(1) as usize) % 12;
    match lang {
        Language::Es => format!("{}, {} de {}", days_es[di], day, months_es[mi]),
        Language::En => format!("{}, {} {}", days_en[di], months_en[mi], day),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_dates_in_both_languages() {
        assert_eq!(format_local_date(0, 20, 12, Language::Es), "Domingo, 20 de diciembre");
        assert_eq!(format_local_date(1, 5, 1, Language::En), "Monday, January 5");
    }
}
