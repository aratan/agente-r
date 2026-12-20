//! Calculadora simple en Rust
//! Soporta: suma, resta, multiplicación, división

use std::io::{self, Write};

fn main() {
    println!("=== Calculadora Simple ===");
    println!("Operaciones: +, -, *, /");
    println!("Escribe 'salir' para terminar\n");

    loop {
        // Pedir operación
        println!("Introduce una operación (ej: 5 + 3):");
        let mut input = String::new();
        io::stdin().read_line(&mut input).expect("Error al leer");

        let input = input.trim();
        if input.eq_ignore_ascii_case("salir") {
            println!("¡Hasta luego!");
            break;
        }

        // Parsear la operación
        match parse_operation(input) {
            Some((a, op, b)) => {
                match calculate(a, op, b) {
                    Ok(result) => println!("Resultado: {}\n", result),
                    Err(e) => println!("Error: {}\n", e),
                }
            }
            None => {
                println!("Formato inválido. Usa: número operador número\n");
            }
        }
    }
}

/// Parsea una operación como "5 + 3" en (5.0, '+', 3.0)
fn parse_operation(input: &str) -> Option<(f64, char, f64)> {
    let parts: Vec<&str> = input.split_whitespace().collect();
    
    if parts.len() != 3 {
        return None;
    }

    let a: f64 = parts[0].parse().ok()?;
    let op: char = parts[1].chars().next()?;
    let b: f64 = parts[2].parse().ok()?;

    Some((a, op, b))
}

/// Realiza el cálculo según el operador
fn calculate(a: f64, op: char, b: f64) -> Result<f64, String> {
    match op {
        '+' => Ok(a + b),
        '-' => Ok(a - b),
        '*' => Ok(a * b),
        '/' => {
            if b == 0.0 {
                Err("División por cero".to_string())
            } else {
                Ok(a / b)
            }
        }
        _ => Err(format!("Operador '{}' no reconocido", op)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_operation() {
        assert_eq!(parse_operation("5 + 3"), Some((5.0, '+', 3.0)));
        assert_eq!(parse_operation("10.5 * 2"), Some((10.5, '*', 2.0)));
        assert_eq!(parse_operation("invalid"), None);
    }

    #[test]
    fn test_calculate() {
        assert_eq!(calculate(5.0, '+', 3.0), Ok(8.0));
        assert_eq!(calculate(10.0, '-', 4.0), Ok(6.0));
        assert_eq!(calculate(3.0, '*', 7.0), Ok(21.0));
        assert_eq!(calculate(15.0, '/', 3.0), Ok(5.0));
    }

    #[test]
    fn test_division_by_zero() {
        assert!(calculate(5.0, '/', 0.0).is_err());
    }
}