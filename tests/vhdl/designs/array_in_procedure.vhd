-- §4.2.2: a function whose own parameters, variables and result all have a
-- static size calls a procedure with unconstrained parameters. The procedure
-- slices them at a moving position (long division, as in numeric_std).
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity array_in_procedure is
end entity;

architecture test of array_in_procedure is
  subtype word is unsigned(7 downto 0);

  procedure divide(num, den : unsigned; quot, rest : out unsigned) is
    variable temp : unsigned(num'length downto 0);
    variable q : unsigned(num'length - 1 downto 0) := (others => '0');
    variable d : unsigned(den'length - 1 downto 0) := den;
    variable top : integer := -1;
  begin
    temp := '0' & num;
    for i in d'range loop
      if d(i) = '1' then
        top := i;
        exit;
      end if;
    end loop;
    assert top >= 0 report "division by zero" severity failure;
    for i in num'length - top - 1 downto 0 loop
      if temp(top + i + 1 downto i) >= '0' & d(top downto 0) then
        temp(top + i + 1 downto i) := temp(top + i + 1 downto i) - ('0' & d(top downto 0));
        q(i) := '1';
      end if;
    end loop;
    quot := q;
    rest := temp(rest'length - 1 downto 0);
  end procedure;

  function ratio(l, r : word) return word is
    variable q, m : word;
  begin
    divide(l, r, q, m);
    return q xor m;
  end function;

  signal clk : std_ulogic := '0';
  signal a : word := to_unsigned(200, 8);
  signal b : word := to_unsigned(3, 8);
begin
  clk <= not clk after 5 ns when now < 60 ns;

  process (clk)
  begin
    if rising_edge(clk) then
      report to_string(to_integer(a)) & " and " & to_string(to_integer(b)) & " give " & to_string(ratio(a, b));
      a <= a + 11;
      b <= b + 5;
    end if;
  end process;
end architecture;
