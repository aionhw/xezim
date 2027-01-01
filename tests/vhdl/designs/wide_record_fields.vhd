-- Fields of a record variable and of a record signal wider than 32 bits, and
-- narrower ones beside them, take the whole value assigned to them (§10.6.2,
-- §10.5.2), from a clocked process and from a procedure.
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity wide_record_fields is
end entity;

architecture sim of wide_record_fields is
  type stage_t is record
    addr  : std_ulogic_vector(63 downto 0);
    op    : std_ulogic_vector(7 downto 0);
    count : unsigned(35 downto 0);
    valid : std_ulogic;
    pair  : std_ulogic_vector(129 downto 0);
  end record;
  signal r   : stage_t;
  signal src : std_ulogic_vector(63 downto 0) := x"0123456789abcdef";
  signal clk : std_ulogic := '0';
begin
  process (clk)
    variable v : stage_t;
    procedure fill(value : in std_ulogic_vector(63 downto 0)) is
    begin
      v.pair := "10" & value & not value;
      v.count := unsigned(value(35 downto 0)) + 1;
    end procedure;
  begin
    if rising_edge(clk) then
      v.addr := src;
      v.op := src(47 downto 40);
      v.valid := src(0);
      fill(src);
      r <= v;
    end if;
  end process;

  process
  begin
    for i in 0 to 1 loop
      wait for 1 ns;
      clk <= '1';
      wait for 1 ns;
      report "addr " & to_hstring(r.addr) & " op " & to_hstring(r.op);
      report "count " & to_hstring(std_ulogic_vector(r.count)) & " valid " & std_ulogic'image(r.valid);
      report "pair " & to_hstring(r.pair);
      src <= not src;
      clk <= '0';
    end loop;
    wait;
  end process;
end architecture;
